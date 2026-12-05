use taji_chart::PaneId;
use thiserror::Error;

use crate::tree::TreeError;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PaneLayoutError {
    /// A layout names a pane that was never inserted.
    #[error("layout references pane {0} which is not in workspace.panes")]
    LayoutReferencesUnknownPane(PaneId),

    /// No active desk, or a verb that needs a pane on a desk with none.
    #[error("no active pane: the desk holds no panes")]
    NoActivePane,

    /// A tree verb refused: no room to split, an unknown pane or split, more
    /// panes than a preset's slots.
    #[error(transparent)]
    Tree(#[from] TreeError),

    /// `popup` of one kind while a pane of another kind is the popup; the
    /// popup is closed first, never replaced.
    #[error("a pane of another kind is the popup")]
    PopupOpen,

    /// A layout id the desk does not hold.
    #[error("no layout {0}")]
    UnknownLayout(u32),

    /// A layout's record would not restore.
    #[error("layout {0} did not restore: {1}")]
    Restore(u32, String),
}

pub type Result<T> = std::result::Result<T, PaneLayoutError>;
