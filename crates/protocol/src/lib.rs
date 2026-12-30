pub mod frame;
pub mod profile;
pub mod rgb565;
pub mod schedule;

pub use frame::{HEADER_SIZE, assemble_frame, frame_header, round_up};
pub use profile::{DeviceCatalog, DeviceProfile, FlipMode, FrameEncoding, Rgb565ByteOrder};
pub use rgb565::encode_bgra_oriented;
pub use schedule::{DisplayScheduler, FramePump, fnv1a64};
