//! Read and write KiCad boards (`.kicad_pcb`), edit them, and produce a canonical JSON dump.
//!
//! Every change is checked against KiCad itself: `dump(read_board(f))` is compared with KiCad's own dump of `f`,
//! and every written file is loaded and re-saved by KiCad.

mod build;
pub mod dump;
mod edit;
pub mod geom;
pub mod model;
mod place;
pub mod sexpr;
mod to_dump;
pub mod writer;

pub use build::{Placement, SwapReport};
pub use edit::TextItem;
pub use model::Board;

use std::fmt;
use std::path::Path;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The file is not a valid `.kicad_pcb` S-expression; `offset` is the byte offset.
    Parse {
        offset: usize,
        message: String,
    },
    /// The S-expression is valid but not a board we understand.
    Model(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Parse { offset, message } => {
                write!(f, "parse error at byte {offset}: {message}")
            }
            Error::Model(m) => write!(f, "model: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Read a `.kicad_pcb` file, and the `.kicad_pro` next to it when there is one (board rules and net
/// classes live there).
pub fn read_board(path: &Path) -> Result<Board> {
    let text = std::fs::read_to_string(path)?;
    let project = std::fs::read_to_string(path.with_extension("kicad_pro")).ok();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    read_board_str(&text, &name, project.as_deref())
}

/// [`read_board`] from text: the board file, its name (no directory) and the project file, if any.
pub fn read_board_str(text: &str, file_name: &str, project: Option<&str>) -> Result<Board> {
    Board::from_doc(sexpr::parse(text)?, file_name, project)
}

/// Write a board back to `.kicad_pcb`, keeping everything we did not change. The edits it supports
/// are listed in [`writer`] and in [`Board::set_property`] and the other tree edits. The `.kicad_pro` next to it
/// is written too when an edit changed it ([`Board::set_net_class`], [`Board::rename_net`]).
pub fn write_board(board: &Board, path: &Path) -> Result<()> {
    std::fs::write(path, writer::to_text(board)?)?;
    if let (true, Some(p)) = (board.project_edited(), board.project_text()) {
        std::fs::write(path.with_extension("kicad_pro"), p)?;
    }
    Ok(())
}

/// The canonical dump of a board (`schema/board-dump.schema.json`).
pub fn dump(board: &Board) -> dump::BoardDump {
    to_dump::dump(board)
}
