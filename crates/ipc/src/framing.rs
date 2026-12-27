use crate::pipe::IpcError;
use serde::{Serialize, de::DeserializeOwned};
use std::io::{Read, Write};

/// 单条 IPC 帧最大负载（1 MiB），防止恶意或损坏帧导致内存耗尽。
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// 写入一帧 JSON：4 字节小端无符号长度前缀 + UTF-8 JSON 负载，并立即 flush。
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> Result<(), IpcError> {
    let payload = serde_json::to_vec(value)?;
    if payload.is_empty() || payload.len() > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge {
            len: payload.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    let len_u32 = u32::try_from(payload.len()).map_err(|_| IpcError::FrameTooLarge {
        len: payload.len(),
        max: MAX_FRAME_BYTES,
    })?;
    writer.write_all(&len_u32.to_le_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

/// 读取一帧 JSON；长度为 0 或超过 [`MAX_FRAME_BYTES`] 时返回 `FrameTooLarge`，不分配对应缓冲区。
pub fn read_frame<R: Read, T: DeserializeOwned>(reader: &mut R) -> Result<T, IpcError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge {
            len,
            max: MAX_FRAME_BYTES,
        });
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    let value = serde_json::from_slice(&payload)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{IpcRequest, IpcResponse};
    use std::io::Cursor;

    #[test]
    fn roundtrips_ipc_frames() {
        let req = IpcRequest::OpenTargets {
            files: vec![r"D:\Project\main.rs".to_string()],
            force_picker: true,
            elevate: false,
        };
        let mut buf = Vec::new();
        write_frame(&mut buf, &req).unwrap();

        let mut cursor = Cursor::new(buf);
        let decoded: IpcRequest = read_frame(&mut cursor).unwrap();
        assert_eq!(decoded, req);
    }

    #[test]
    fn rejects_oversized_or_zero_length_frame() {
        let zero = 0u32.to_le_bytes();
        let err = read_frame::<_, IpcResponse>(&mut Cursor::new(zero)).unwrap_err();
        assert!(matches!(err, IpcError::FrameTooLarge { len: 0, .. }));

        let huge = ((MAX_FRAME_BYTES + 1) as u32).to_le_bytes();
        let err = read_frame::<_, IpcResponse>(&mut Cursor::new(huge)).unwrap_err();
        assert!(matches!(err, IpcError::FrameTooLarge { .. }));
    }
}
