//! Work on a thread of its own, so the window keeps drawing: the one way to start it and to ask
//! each frame whether it is done. What to show meanwhile and what to do with the result belong to
//! the caller, which holds the [`Job`]; dropping the job drops its result.

use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

/// How often a frame is drawn to look for the result when nothing else asks for one.
const LOOK: Duration = Duration::from_millis(33);

pub(super) struct Job<T>(Receiver<T>);

pub(super) enum Poll<T> {
    Running,
    Done(T),
    /// The work panicked, so no result will come.
    Died,
}

impl<T: Send + 'static> Job<T> {
    /// Run `work` on a thread called `name`. An error means the thread could not be started.
    pub(super) fn start(name: &str, work: impl FnOnce() -> T + Send + 'static) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        // Nobody is listening if the job was dropped meanwhile.
        std::thread::Builder::new().name(format!("coppercraft-{name}")).spawn(move || drop(tx.send(work())))?;
        Ok(Self(rx))
    }

    /// The result if it is in (it is given once); while there is none, another frame is asked for.
    pub(super) fn poll(&self, ctx: &egui::Context) -> Poll<T> {
        match self.0.try_recv() {
            Ok(v) => Poll::Done(v),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(LOOK);
                Poll::Running
            }
            Err(TryRecvError::Disconnected) => Poll::Died,
        }
    }

    /// Hold this frame for up to `patience`: short work is then done without a flash of a notice.
    pub(super) fn wait(&self, patience: Duration) -> Poll<T> {
        match self.0.recv_timeout(patience) {
            Ok(v) => Poll::Done(v),
            Err(RecvTimeoutError::Timeout) => Poll::Running,
            Err(RecvTimeoutError::Disconnected) => Poll::Died,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_runs_on_its_own_thread_and_says_when_it_is_done_or_died() {
        let ctx = egui::Context::default();
        let (go, gate) = channel::<()>();
        let job = Job::start("test", move || {
            gate.recv().unwrap();
            std::thread::current().name().map(str::to_string)
        })
        .unwrap();
        assert!(matches!(job.poll(&ctx), Poll::Running) && matches!(job.wait(Duration::from_millis(1)), Poll::Running));
        go.send(()).unwrap();
        assert!(matches!(job.wait(Duration::from_secs(30)), Poll::Done(Some(name)) if name == "coppercraft-test"));
        let job = Job::<()>::start("test", || panic!("on purpose")).unwrap();
        assert!(matches!(job.wait(Duration::from_secs(30)), Poll::Died));
        assert!(matches!(job.poll(&ctx), Poll::Died));
    }
}
