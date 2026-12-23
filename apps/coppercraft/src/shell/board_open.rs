//! Opening a large board without freezing the window. Before a board can be drawn its copper is
//! cut into triangles and its ratsnest worked out, which takes seconds on a board with many
//! planes. A board that heavy is prepared on its own thread while the canvas says "Opening
//! <name>…"; a small board, and any board after an edit, is prepared in the frame as before.

use crate::view::BoardCache;
use coppercraft_drc::Rat;
use coppercraft_model::pcb;
use std::sync::mpsc;

/// The ratsnest kept by the shell: the board it is of, and its lines.
pub(super) type Rats = Option<(pcb::Board, Vec<Rat>)>;

/// What the thread sends back: the cache, and the ratsnest when it is shown.
type Built = (BoardCache, Rats);

/// Boards of at least this [`weight`] open in the background: about a fifth of a second of work.
const HEAVY: usize = 60_000;

pub(super) struct BoardOpen {
    heavy: usize,
    /// The key of the cache being built, and where it arrives.
    job: Option<(u64, mpsc::Receiver<Built>)>,
}

impl Default for BoardOpen {
    fn default() -> Self {
        Self { heavy: HEAVY, job: None }
    }
}

/// How much there is to prepare: every primitive, and every corner of the poured copper.
fn weight(b: &pcb::Board) -> usize {
    let corners = |k: &pcb::Kind| match k {
        pcb::Kind::Pour(p) => p.fill.iter().map(|f| f.outline.len() + f.holes.iter().map(Vec::len).sum::<usize>()).sum(),
        pcb::Kind::Region { polygon, .. } => polygon.outline.len(),
        _ => 1,
    };
    b.items.iter().map(|i| corners(&i.kind)).sum::<usize>() + b.components.iter().flat_map(|c| &c.footprint.items).map(|i| corners(&i.kind)).sum::<usize>()
}

impl BoardOpen {
    /// Whether a board is being opened in the background (timing and screenshot runs wait for it).
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Make `cache` the one for `key`: `Some(rebuilt)` once it is, `None` while a heavy board is
    /// still being opened (draw [`notice`] instead of the board). `shown` is `board` as the canvas
    /// draws it, and `rats` the ratsnest to fill in with it when the ratsnest is shown.
    pub(super) fn ready(&mut self, cache: &mut BoardCache, rats: Option<&mut Rats>, ctx: &egui::Context, key: u64, board: &pcb::Board, shown: &pcb::Board) -> Option<bool> {
        if cache.is_for(key) {
            self.job = None;
            return Some(false);
        }
        if let Some((_, rx)) = self.job.as_ref().filter(|j| j.0 == key) {
            return match rx.try_recv() {
                Ok((built, lines)) => {
                    *cache = built;
                    if let (Some(rats), Some(lines)) = (rats, lines) {
                        *rats = Some(lines);
                    }
                    self.job = None;
                    Some(true)
                }
                Err(mpsc::TryRecvError::Empty) => None,
                // The thread died: do the work here, where a failure is seen.
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    Some(cache.update(key, shown))
                }
            };
        }
        // An edit to the board already on screen is redrawn in its own frame, never blanked.
        if cache.shows(shown) || weight(shown) < self.heavy {
            self.job = None;
            return Some(cache.update(key, shown));
        }
        let (tx, rx) = mpsc::channel();
        let (drawn, whole, ctx) = (shown.clone(), rats.is_some().then(|| board.clone()), ctx.clone());
        let work = move || {
            // The ratsnest is one long sum on one core: work it out beside the cache.
            let (built, lines) = std::thread::scope(|scope| {
                let lines = scope.spawn(|| whole.as_ref().map(coppercraft_drc::ratsnest));
                (BoardCache::build(key, &drawn), lines.join().ok().flatten())
            });
            let rats = whole.zip(lines);
            // Nobody is listening if the board changed or closed meanwhile.
            let _ = tx.send((built, rats));
            ctx.request_repaint();
        };
        match std::thread::Builder::new().name("coppercraft-board-open".into()).spawn(work) {
            Ok(_) => {
                self.job = Some((key, rx));
                None
            }
            Err(_) => Some(cache.update(key, shown)),
        }
    }
}

/// "Opening <name>…" in the middle of the canvas, with a spinner, while the board is prepared.
pub(super) fn notice(ui: &egui::Ui, canvas: egui::Rect, name: &str) {
    let p = ui.painter_at(canvas);
    let text = p.layout_no_wrap(format!("Opening {name}…"), egui::FontId::proportional(14.0), egui::Color32::from_gray(0xDF));
    let size = text.size() + egui::vec2(16.0 + 10.0, 0.0);
    let at = canvas.center() - size / 2.0;
    p.rect_filled(egui::Rect::from_min_size(at, size).expand2(egui::vec2(14.0, 10.0)), 6.0, egui::Color32::from_gray(0x2C));
    egui::Spinner::new().paint_at(ui, egui::Rect::from_min_size(at + egui::vec2(0.0, (size.y - 16.0) / 2.0), egui::Vec2::splat(16.0)));
    p.galley(at + egui::vec2(26.0, 0.0), text, egui::Color32::from_gray(0xDF));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A board with a track and two pads of one net, so it has a ratsnest line.
    fn board() -> pcb::Board {
        let mut s = coppercraft_engine::session();
        for (command, params) in [
            ("project.new", serde_json::json!({"name": "T"})),
            ("pcb.board.add", serde_json::json!({"name": "B"})),
            ("pcb.place.pad", serde_json::json!({"at": ["1mm", "1mm"], "net": "A"})),
            ("pcb.place.pad", serde_json::json!({"at": ["9mm", "1mm"], "net": "A"})),
        ] {
            s.run(command, params).unwrap_or_else(|e| panic!("{command}: {e}"));
        }
        pcb::Board::clone(&s.project.boards[0])
    }

    #[test]
    fn a_heavy_board_opens_in_the_background_and_an_edit_to_it_does_not() {
        let (b, ctx) = (board(), egui::Context::default());
        let (mut cache, mut rats): (BoardCache, Rats) = Default::default();
        // A light board is ready in the same frame.
        let mut open = BoardOpen::default();
        assert_eq!(open.ready(&mut cache, Some(&mut rats), &ctx, 1, &b, &b), Some(true));
        assert!(!open.busy() && rats.is_none(), "the canvas works a light board's ratsnest out itself");
        // Made heavy, it is not ready at once, and the window keeps running until it is.
        let (mut cache, mut open) = (BoardCache::default(), BoardOpen { heavy: 0, job: None });
        assert_eq!(open.ready(&mut cache, Some(&mut rats), &ctx, 1, &b, &b), None);
        assert!(open.busy() && !cache.is_for(1));
        let start = std::time::Instant::now();
        let ready = loop {
            if let Some(ready) = open.ready(&mut cache, Some(&mut rats), &ctx, 1, &b, &b) {
                break ready;
            }
            assert!(start.elapsed().as_secs() < 30, "the board never opened");
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert!(ready && !open.busy() && cache.is_for(1));
        assert_eq!(rats.as_ref().map(|r| (r.0 == b, r.1.len())), Some((true, coppercraft_drc::ratsnest(&b).len())));
        assert_eq!(open.ready(&mut cache, None, &ctx, 1, &b, &b), Some(false));
        // An edit (a new key for the board on screen) redraws in its own frame.
        assert_eq!(open.ready(&mut cache, None, &ctx, 2, &b, &b), Some(true));
        // A result for a key that is no longer wanted is dropped and the board opened again.
        let (mut cache, mut open) = (BoardCache::default(), BoardOpen { heavy: 0, job: None });
        assert_eq!(open.ready(&mut cache, None, &ctx, 3, &b, &b), None);
        assert_eq!(open.ready(&mut cache, None, &ctx, 4, &b, &b), None);
        assert_eq!(open.job.as_ref().map(|j| j.0), Some(4));
    }
}
