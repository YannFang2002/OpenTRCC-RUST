//! PresentMon-based frame-rate collection for the foreground or a pinned game.

mod parser;
mod source;
mod tracker;

pub use parser::{PresentMonCsvParser, PresentMonFrame};
pub use source::{PresentMonSource, foreground_process_id};
pub use tracker::{FrameRateReading, FrameRateTracker, percentile_fps};
