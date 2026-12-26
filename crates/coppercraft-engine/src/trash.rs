//! The system's Trash: the Trash on macOS and Linux, the Recycle Bin on Windows.

use std::path::Path;

/// Move `file` there, or leave it where it is and say why: it is never deleted for good.
pub(crate) fn to_trash(file: &Path) -> Result<(), String> {
    #[allow(unused_mut, reason = "only macOS has a choice to make")]
    let mut trash = trash::TrashContext::new();
    // The other way asks Finder, which needs the user's leave to be controlled by this app.
    #[cfg(target_os = "macos")]
    trash::macos::TrashContextExtMacos::set_delete_method(&mut trash, trash::macos::DeleteMethod::NsFileManager);
    trash.delete(file).map_err(|e| format!("it could not be moved to the Trash ({e})"))
}
