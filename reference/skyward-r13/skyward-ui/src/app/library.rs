//! Read-only package catalog with explicit access to each installation directory.
use super::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryItem { pub label:String, pub path:String, pub detail:String }
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library { pub items:Option<Result<Vec<LibraryItem>,String>>, pub page:usize }
pub const LIB_PAGE:usize=7;
impl App {
    pub fn library_ready(&mut self, rows:Result<Vec<LibraryItem>,String>) {
        self.state.library.items=Some(rows);
        self.refresh();
    }
}
