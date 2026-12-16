//! 项目族包纯校验子树。

use super::*;

macro_rules! ensure_package {
    ($condition:expr, $($arg:tt)*) => {
        if !$condition {
            return Err(format!($($arg)*));
        }
    };
}

mod common;
mod media;

#[cfg(test)]
pub(crate) use common::validate_media_bytes;
pub(crate) use media::validate_media_manifest;
