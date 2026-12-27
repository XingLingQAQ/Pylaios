pub mod framing;
pub mod pipe;
pub mod protocol;

pub use framing::{MAX_FRAME_BYTES, read_frame, write_frame};
pub use pipe::{IpcError, PipeServer, default_pipe_name, picker_host_pipe_name, send_request};
pub use protocol::{IpcRequest, IpcResponse};
