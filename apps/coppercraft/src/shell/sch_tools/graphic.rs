//! Place > Drawing Tools > Graphic: choose a PNG file, then click two opposite corners of the box
//! it goes in. The picture keeps its proportions inside that box.

use super::super::Shell;
use super::Tool;
use coppercraft_model::geom::Point;
use serde_json::json;

impl Shell {
    /// Ask for the picture. None when cancelled.
    pub(super) fn graphic_pick(&self) -> Option<Tool> {
        let mut dlg = crate::shell::dialog::FileDialog::new().set_title("Picture to place").add_filter("PNG image", &["png"]);
        if let Some(dir) = self.session.path.as_deref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        dlg.pick_file().map(|p| Tool::Graphic { path: p.display().to_string(), first: None })
    }

    /// The first click is one corner, the second places the picture. A file that is not a PNG says
    /// so and ends the tool, as no click could place it.
    pub(super) fn graphic_click(&mut self, sheet: usize, at: Point, path: String, first: Option<Point>) {
        self.st.tool = match first {
            None => Some(Tool::Graphic { path, first: Some(at) }),
            Some(a) => {
                self.engine("sch.place.drawing_tools.graphic", json!({"sheet": sheet, "path": path, "a": [a.x, a.y], "b": [at.x, at.y]}));
                None
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{DocKind, Shell};
    use super::super::Tool;
    use crate::shell::tools::Click;
    use coppercraft_model::geom::{mil, pt};
    use coppercraft_model::sch;

    #[test]
    fn two_clicks_place_the_chosen_picture() {
        let file = std::env::temp_dir().join(format!("coppercraft-graphic-{}.png", std::process::id()));
        image::RgbaImage::new(4, 2).save(&file).unwrap();
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|d| d.kind == DocKind::Schematic).unwrap();
        shell.st.tool = Some(Tool::Graphic { path: file.display().to_string(), first: None });
        assert_eq!(shell.sch_tool_name(), Some("Graphic"));
        assert!(shell.sch_tool_click(pt(mil(1000.0), mil(1000.0)), Click::Left));
        assert!(shell.session.project.sheets[0].items.is_empty(), "the first click only sets a corner");
        assert!(shell.sch_tool_click(pt(mil(3000.0), mil(2000.0)), Click::Left));
        assert!(shell.st.tool.is_none());
        assert!(matches!(&shell.session.project.sheets[0].items[0].kind, sch::Kind::Image(i) if i.keep_aspect));
        let _ = std::fs::remove_file(&file);
    }
}
