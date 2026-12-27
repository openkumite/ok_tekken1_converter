//! The Tekken converter (PlayStation, USA, SLUS-00006): the disc's fighters, arenas, sounds, music, movies and
//! pictures in open formats. It reads a disc image through ok_converter_common and writes into any `Vfs`; the
//! formats are in docs/reference/tekken1/engine.md.

#![allow(clippy::needless_range_loop)] // matrix, joint and channel indices

pub mod anim;
pub mod convert_all;
pub mod cords;
pub mod exe;
pub mod export_characters;
pub mod export_media;
pub mod export_stages;
pub mod glb;
pub mod kmd;
pub mod math;
pub mod ps1;
