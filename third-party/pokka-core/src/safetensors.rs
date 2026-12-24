use half::{bf16, f16};
use serde::Deserialize;
use std::borrow::Cow;
#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::fs::File;
#[cfg(not(target_arch = "wasm32"))]
use std::io::{Read, Seek, SeekFrom};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DType {
    F32,
    F16,
    BF16,
    U32,
    I32,
    U8,
}

impl DType {
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "F32" => Ok(DType::F32),
            "F16" => Ok(DType::F16),
            "BF16" => Ok(DType::BF16),
            "U32" => Ok(DType::U32),
            "I32" => Ok(DType::I32),
            "U8" => Ok(DType::U8),
            other => Err(format!("Unsupported safetensors dtype: {other}")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TensorInfo {
    pub dtype: DType,
    pub shape: Vec<usize>,
    pub start: usize,
    pub end: usize,
}

#[derive(Deserialize)]
struct RawTensorInfo {
    dtype: String,
    shape: Vec<usize>,
    data_offsets: [usize; 2],
}

enum Source<'a> {
    Bytes(&'a [u8]),
    #[cfg(not(target_arch = "wasm32"))]
    File {
        file: RefCell<File>,
        data_start: u64,
    },
}

pub struct SafeTensors<'a> {
    source: Source<'a>,
    tensors: HashMap<String, TensorInfo>,
}

fn parse_header(
    header_bytes: &[u8],
    data_len: usize,
) -> Result<HashMap<String, TensorInfo>, String> {
    let header_str = std::str::from_utf8(header_bytes)
        .map_err(|e| format!("Invalid UTF-8 in safetensors header: {e}"))?;
    let raw_map: HashMap<String, serde_json::Value> = serde_json::from_str(header_str)
        .map_err(|e| format!("Invalid JSON in safetensors header: {e}"))?;

    let mut tensors = HashMap::with_capacity(raw_map.len());
    for (k, v) in raw_map {
        if k == "__metadata__" {
            continue;
        }
        let info: RawTensorInfo =
            serde_json::from_value(v).map_err(|e| format!("Invalid tensor entry '{k}': {e}"))?;
        let dtype = DType::from_str(&info.dtype)?;
        let [start, end] = info.data_offsets;
        if end > data_len || start > end {
            return Err(format!(
                "Tensor '{k}' offsets [{start}, {end}] out of bounds ({data_len})"
            ));
        }
        tensors.insert(
            k,
            TensorInfo {
                dtype,
                shape: info.shape,
                start,
                end,
            },
        );
    }
    Ok(tensors)
}

impl<'a> SafeTensors<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() < 8 {
            return Err("Safetensors file too short".into());
        }
        let header_len = u64::from_le_bytes(bytes[0..8].try_into().unwrap()) as usize;
        if header_len > bytes.len() - 8 {
            return Err(format!(
                "Invalid safetensors header length: {header_len} > {}",
                bytes.len() - 8
            ));
        }
        let data = &bytes[8 + header_len..];
        let tensors = parse_header(&bytes[8..8 + header_len], data.len())?;
        Ok(Self {
            source: Source::Bytes(data),
            tensors,
        })
    }

    /// Open a safetensors file and parse only its header; tensor payloads are read on demand
    /// one tensor at a time without buffering the entire file in RAM.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: impl AsRef<Path>) -> Result<SafeTensors<'static>, String> {
        let mut file = File::open(path.as_ref())
            .map_err(|e| format!("Failed to open {}: {e}", path.as_ref().display()))?;
        let file_len = file
            .metadata()
            .map_err(|e| format!("Failed to stat {}: {e}", path.as_ref().display()))?
            .len();
        if file_len < 8 {
            return Err("Safetensors file too short".into());
        }
        let mut len_buf = [0u8; 8];
        file.read_exact(&mut len_buf)
            .map_err(|e| format!("Failed to read safetensors header length: {e}"))?;
        let header_len_u64 = u64::from_le_bytes(len_buf);
        if 8u64
            .checked_add(header_len_u64)
            .is_none_or(|end| end > file_len)
        {
            return Err(format!(
                "Invalid safetensors header length: {header_len_u64} > {}",
                file_len - 8
            ));
        }
        let header_len = header_len_u64 as usize;
        let mut header_bytes = vec![0u8; header_len];
        file.read_exact(&mut header_bytes)
            .map_err(|e| format!("Failed to read safetensors header: {e}"))?;
        let data_start = 8 + header_len_u64;
        let data_len = (file_len - data_start) as usize;
        let tensors = parse_header(&header_bytes, data_len)?;
        Ok(SafeTensors {
            source: Source::File {
                file: RefCell::new(file),
                data_start,
            },
            tensors,
        })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    pub fn info(&self, name: &str) -> Result<&TensorInfo, String> {
        self.tensors
            .get(name)
            .ok_or_else(|| format!("Missing tensor '{name}'"))
    }

    fn read_raw(&self, name: &str) -> Result<(&TensorInfo, Cow<'a, [u8]>), String> {
        let info = self.info(name)?;
        match &self.source {
            Source::Bytes(data) => Ok((info, Cow::Borrowed(&data[info.start..info.end]))),
            #[cfg(not(target_arch = "wasm32"))]
            Source::File { file, data_start } => {
                let len = info.end - info.start;
                let mut buf = vec![0u8; len];
                let mut f = file.borrow_mut();
                f.seek(SeekFrom::Start(data_start + info.start as u64))
                    .map_err(|e| format!("Failed to seek to tensor '{name}': {e}"))?;
                f.read_exact(&mut buf)
                    .map_err(|e| format!("Failed to read tensor '{name}': {e}"))?;
                Ok((info, Cow::Owned(buf)))
            }
        }
    }

    /// Read a native-endian primitive tensor (`f32`, `u16`, `u32`) directly into its
    /// destination `Vec<T>` without allocating an intermediate `Vec<u8>` or byte-swapping.
    #[cfg(target_endian = "little")]
    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
    fn read_le_vec<T: Copy + Default>(
        &self,
        info: &TensorInfo,
        name: &str,
    ) -> Result<Vec<T>, String> {
        let elem = std::mem::size_of::<T>();
        let byte_len = info.end - info.start;
        let n = byte_len / elem;
        let used_bytes = n * elem;
        let mut out = vec![T::default(); n];
        // SAFETY: `T` is a plain primitive (`f32`/`u16`/`u32`) with no invalid bit patterns
        // and `out` is initialized for `used_bytes` contiguous bytes.
        let dst =
            unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<u8>(), used_bytes) };
        match &self.source {
            Source::Bytes(data) => dst.copy_from_slice(&data[info.start..info.start + used_bytes]),
            #[cfg(not(target_arch = "wasm32"))]
            Source::File { file, data_start } => {
                let mut f = file.borrow_mut();
                f.seek(SeekFrom::Start(data_start + info.start as u64))
                    .map_err(|e| format!("Failed to seek to tensor '{name}': {e}"))?;
                f.read_exact(dst)
                    .map_err(|e| format!("Failed to read tensor '{name}': {e}"))?;
            }
        }
        Ok(out)
    }

    pub fn load_f32(&self, name: &str) -> Result<(Vec<usize>, Vec<f32>), String> {
        let info = self.info(name)?;
        let out = match info.dtype {
            DType::F32 => {
                #[cfg(target_endian = "little")]
                {
                    self.read_le_vec::<f32>(info, name)?
                }
                #[cfg(not(target_endian = "little"))]
                {
                    let (_, raw) = self.read_raw(name)?;
                    raw.as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(f32::from_le_bytes)
                        .collect()
                }
            }
            DType::F16 => {
                let (_, raw) = self.read_raw(name)?;
                raw.as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(|b| f16::from_le_bytes(b).to_f32())
                    .collect()
            }
            DType::BF16 => {
                let (_, raw) = self.read_raw(name)?;
                raw.as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(|b| bf16::from_le_bytes(b).to_f32())
                    .collect()
            }
            other => {
                return Err(format!("Cannot load tensor '{name}' ({other:?}) as f32"));
            }
        };
        Ok((info.shape.clone(), out))
    }

    /// Load a floating-point tensor as IEEE-754 `f16` bit patterns (`u16`).
    /// For `F16` tensors this preserves exact bits while halving RAM vs `Vec<f32>`.
    pub fn load_f16_bits(&self, name: &str) -> Result<(Vec<usize>, Vec<u16>), String> {
        let info = self.info(name)?;
        let out = match info.dtype {
            DType::F16 => {
                #[cfg(target_endian = "little")]
                {
                    self.read_le_vec::<u16>(info, name)?
                }
                #[cfg(not(target_endian = "little"))]
                {
                    let (_, raw) = self.read_raw(name)?;
                    raw.as_chunks::<2>()
                        .0
                        .iter()
                        .copied()
                        .map(u16::from_le_bytes)
                        .collect()
                }
            }
            DType::F32 => {
                let (_, raw) = self.read_raw(name)?;
                raw.as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(|b| f16::from_f32(f32::from_le_bytes(b)).to_bits())
                    .collect()
            }
            DType::BF16 => {
                let (_, raw) = self.read_raw(name)?;
                raw.as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(|b| f16::from_f32(bf16::from_le_bytes(b).to_f32()).to_bits())
                    .collect()
            }
            other => {
                return Err(format!("Cannot load tensor '{name}' ({other:?}) as f16"));
            }
        };
        Ok((info.shape.clone(), out))
    }

    pub fn load_u32(&self, name: &str) -> Result<(Vec<usize>, Vec<u32>), String> {
        let info = self.info(name)?;
        if info.dtype != DType::U32 {
            return Err(format!("Expected U32 for '{name}', got {:?}", info.dtype));
        }
        #[cfg(target_endian = "little")]
        let v = self.read_le_vec::<u32>(info, name)?;
        #[cfg(not(target_endian = "little"))]
        let v = {
            let (_, raw) = self.read_raw(name)?;
            raw.as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes)
                .collect()
        };
        Ok((info.shape.clone(), v))
    }

    pub fn load_u8_packed(&self, name: &str) -> Result<(Vec<usize>, Vec<u8>), String> {
        let (info, raw) = self.read_raw(name)?;
        match info.dtype {
            DType::U32 | DType::U8 => Ok((info.shape.clone(), raw.into_owned())),
            other => Err(format!("Expected U32/U8 for '{name}', got {other:?}")),
        }
    }
}
