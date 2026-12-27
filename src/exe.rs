//! The game's program (TEKKEN.EXE) by RAM address, and the names of what its tables number.

use crate::math::V3;
use crate::ps1::{Files, i16_, tail, u16_, u32_};
use anyhow::{Context, Result};

/// The program on the disc (SLUS_000.06 only starts it).
pub const EXE_FILE: &str = "TEKKEN.EXE";
const LOAD: u32 = 0x8001_0000;

pub struct Exe(pub Vec<u8>);

impl Exe {
    pub fn read(files: &mut Files) -> Result<Exe> {
        Ok(Exe(files.read(EXE_FILE)?))
    }
    /// The bytes from a RAM address on.
    pub fn at(&self, addr: u32) -> Result<&[u8]> {
        let o = addr.checked_sub(LOAD).with_context(|| format!("{addr:#x} is not in {EXE_FILE}"))?;
        tail(&self.0, o as usize + 0x800)
    }
    pub fn u16(&self, addr: u32) -> Result<u16> {
        u16_(self.at(addr)?, 0)
    }
    pub fn i16(&self, addr: u32) -> Result<i16> {
        i16_(self.at(addr)?, 0)
    }
    pub fn u32(&self, addr: u32) -> Result<u32> {
        u32_(self.at(addr)?, 0)
    }
    /// Three s16.
    pub fn v3(&self, addr: u32) -> Result<V3> {
        Ok([self.i16(addr)? as f32, self.i16(addr + 2)? as f32, self.i16(addr + 4)? as f32])
    }
}

/// Characters by id: 0..17 in their first costume, 17..34 in their second, 34 Devil.
pub const CHARACTERS: usize = 35;
pub const DEVIL: usize = 34;
/// The characters with two costumes: the archive's name and the character's.
pub const FIGHTERS: [(&str, &str); 17] = [
    ("KAZUYA", "Kazuya"),
    ("PAUL", "Paul"),
    ("LAW", "Law"),
    ("JACK", "Jack"),
    ("NINA", "Nina"),
    ("KING", "King"),
    ("YOSHIMIT", "Yoshimitsu"),
    ("CHAN", "Michelle"),
    ("ROUSHI", "Wang"),
    ("PAPA", "Heihachi"),
    ("LEE", "Lee"),
    ("P_JACK", "P.Jack"),
    ("A_KING", "Armor King"),
    ("ANNA", "Anna"),
    ("SUMO", "Ganryu"),
    ("KUMA", "Kuma"),
    ("KUNIMITS", "Kunimitsu"),
];

pub fn character_name(id: usize) -> String {
    if id == DEVIL { "Devil".into() } else { format!("{} (costume {})", FIGHTERS[id % 17].1, id / 17 + 1) }
}

/// The archive of a character: the first costumes and Devil in OMOTE, the second (six letters of the name) in URA.
pub fn character_file(id: usize) -> String {
    let stem = FIGHTERS[id % 17].0;
    match id {
        DEVIL => "CHAR_CD/OMOTE/DEVIL.ARC".into(),
        0..17 => format!("CHAR_CD/OMOTE/{stem}.ARC"),
        _ => format!("CHAR_CD/URA/N_{}.ARC", &stem[..stem.len().min(6)]),
    }
}

/// The arenas in the disc's order (BG/STG00GRS. ...). The disc has three-letter codes; these are the places the
/// pictures show.
pub const STAGES: [&str; 11] = [
    "Windermere",
    "Kyoto",
    "Acropolis",
    "Chiba Marine Stadium",
    "Monument Valley",
    "King George Island",
    "Fiji",
    "Venice",
    "Angkor Wat",
    "Szechwan",
    "Chicago",
];

/// The CD tracks of the two soundtracks: u8 [2][14], 11 stages, the menus, two of the name entry.
const BGM_TABLE: u32 = 0x8001_dfb0;

/// What plays a CD track.
pub fn track_name(exe: &Exe, track: u8) -> Result<String> {
    for set in 0..2 {
        let tracks = &exe.at(BGM_TABLE + 14 * set)?;
        if let Some(i) = tracks.iter().take(14).position(|t| *t == track) {
            return Ok(match i {
                0..=10 => format!("{} (set {})", STAGES[i], set + 1),
                11 => format!("Menu (set {})", set + 1),
                _ => format!("Name entry {}", i - 11),
            });
        }
    }
    Ok("not played by the BGM table".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_files() {
        assert_eq!(
            (character_name(23), character_file(23)),
            ("Yoshimitsu (costume 2)".into(), "CHAR_CD/URA/N_YOSHIM.ARC".into())
        );
        assert_eq!((character_name(34), character_file(34)), ("Devil".into(), "CHAR_CD/OMOTE/DEVIL.ARC".into()));
    }
}
