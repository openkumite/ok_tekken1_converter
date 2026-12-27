# Tekken (PS1, USA, SLUS-00006): formats

All numbers are little-endian. "Sector": 2048 bytes. RAM addresses are TEKKEN.EXE's, loaded at 0x80010000: file offset
= address - 0x80010000 + 0x800.

## Disc

Track 1 is Mode 2 data, tracks 2 to 28 CD audio (two seconds of pregap each; track 28 is silence).

| File | What |
|---|---|
| `SLUS_000.06`, `TEKKEN.EXE` | the starter; the game |
| `CHAR_CD/OMOTE/*.ARC` | 18 characters: first costumes and DEVIL |
| `CHAR_CD/URA/N_*.ARC` | 17 second costumes (six letters of the name) |
| `BG/STGnnXXX.` | 11 arenas (the names end in a dot) |
| `TIZ/*.TIA` | the menus' pictures |
| `ETC/ALPH.KMZ` | the name entry's letters |
| `SNDDAT/{COMMON,SYSVOICE,END_SML}.{VH,VB}` | the system's sound banks |
| `MOVIE/*.STR` | 12 movies |

Character ids: 0 KAZUYA, 1 PAUL, 2 LAW, 3 JACK, 4 NINA, 5 KING, 6 YOSHIMIT(su), 7 CHAN (Michelle), 8 ROUSHI (Wang),
9 PAPA (Heihachi), 10 LEE, 11 P_JACK, 12 A_KING, 13 ANNA, 14 SUMO (Ganryu), 15 KUMA, 16 KUNIMITS(u); the second costume
is id + 17; 34 is DEVIL. SELECT.TIA's pictures 0 to 17 are the portraits (17: Devil).

## Containers

- **arc**: u32 n; n x {u32 offset, u32 size}, from its start.
- **LZ**: control bytes read from bit 0, each ending at its top set bit. 1: a literal byte. 0: a big-endian word, 5 bits
  of length (0: 32) and 11 of distance (0: 2048). A zero control byte ends the stream.

## Character archive

u32 [0, 4, model, VAB header, VAB body, moves, -1]: the parts' sizes in sectors; the parts follow from sector 1. The
model part is an arc: 0 the shadow's model (LZ), 1 the model (KMD, LZ), 2 an arc of TIM files, 3 the hit spark's TIMs
(LZ, 32 x 32, 4 bits).

### KMD

u32 0x41, u32 0, u32 n; n objects of s32 [7]; offsets are from byte 12.

| Word | A body part | A cord's link (word 3 is 0) |
|---|---|---|
| 0 | u32 count, then the vertices | the vertices |
| 1 | the vertices' number | the same |
| 2 | texture list | |
| 4 | index list | packets |
| 5 | triangles in all | packets' number |

A vertex is s16 x, y, z, 0. The two lists run side by side: u32 number of triangles, the triangles, u32 number of
quads, the quads. A texture entry has a word per corner: u8 u, v, and in the high half the CLUT (corner 0) or the
texture page (corner 1); an index entry is 4 bytes. **A triangle's texture corner 0 belongs to its vertex 1 and
corner 1 to vertex 0** (drawn by 0x80050064 and 0x8004EA38). Quads are strips (0 1 2, 1 3 2); faces are clockwise.

A link's packet is 20 bytes: (u, v) at +4, +8, +12, +14, CLUT +6, page +10, indices +16 to +19.

### Skeleton

18 joints: root, torso, head, right arm 3 to 6, left arm 7 to 10, pelvis, right leg 12 to 14, left leg 15 to 17.

| Address | What |
|---|---|
| 0x8009E8D8 | s16 [18] parents: -1 0 1 1 3 4 5 1 7 8 9 0 11 12 13 11 15 16 |
| 0x8009E0A4 | u32 [18] the model's object on each joint |
| 0x8009E0F4 + id x 0x34 | u32 the joints' offsets (s16 [18][3], z negated); +6 s16 [18], below 0: the joint has no mesh |

## Moves and motions

The moves part: u32 [0, ids (586), records, cancels, hits, number of records, ...]. A record is 0x2C bytes: +0 u32 the
motion's offset in the part, +0x20 u8 the first frame that hits, +0x21 the last, +0x22 and +0x23 the joints that hit.
The moves all characters share are 0xA7 records at 0x8009AFE0, whose word 0 indexes the u32 offsets at 0x8001E4DC
(from there).

A motion (decoded by 0x800504C8): u16 number of frames; u16 [] where, in halfwords, each 16 frames' block starts. 57
channels: heading, height, travel, then 18 joints x (x, y, z), 65536 a turn. The first block starts with a key: 7 bits
the key's length in halfwords, then 57 x 12 bits (<< 2 for channels 1 and 2, << 5 for the rest). Then a step for every
second frame: 7 bits of length, then per channel a 4-bit code, 8 or more meaning code - 8 and 3 bits of how many more
steps repeat it. Code 0: nothing; 1 to 6: a difference of 2, 2, 4, 4, 6, 6 bits (odd: up, even: down); 7: a 12-bit whole
value, at a block's first step a full key value, else 10 bits and a kind (0 to 3) that says what the odd frame before it
shows. Odd frames are halfway otherwise.

Pose: a joint turns by Rz(-z) Ry(-y) Rx(x) in its parent; the root also moves by (travel x sin heading, -height, -travel
x cos heading). The game adds half a turn to the root, which the converter leaves out.

## Cords

0x8009FA38 + (id % 17) x 0xD0 + costume x 0x68; stepped every frame by 0x80058DE8.

| Offset | What |
|---|---|
| +0 | u16 strands; +4 u32 their joint |
| +8 + 16i | s16 [3] the direction's point; +16 + 16i the root |
| +0x28 | u16 links; +0x2A s16 a link's length |
| +0x34 | u16 whether a plane stops them: +0x38 joint, +0x3C a point, +0x44 the normal's end, +0x4C the side that counts |
| +0x54 | u16 whether a ball does: +0x58 joint, +0x5C centre, +0x64 radius |

A step: gravity 1, a spring of 12/1024 towards the straight, drag 127/128, the floor, plane and ball (which leave 3/4 of
the vertical speed), then the link's length restored, 0.09375 of that correction going into the speed.

## Arenas

u32 offsets of the parts: 0 the floor's 10 x 10 tiles, 1 its sizes (+4 u8 a tile's side in texels), 2 the sprites'
textures, 3 the layers' maps, 8 the layers, 9 the background, 10 the TIMs.

- A tile, 8 bytes: u32 (u, v, page in bits 16 to 24, quarter turns in the top two bits), +6 u16 the CLUT. 6000 units a side.
- The background: s16 [0] layers, [4] scroll, [5] the horizon (half lines); two gradients, each s16 top and height
  (words 6 and 7, 12 and 13) and two colours (bytes 16 and 20, 32 and 36).
- A layer, 0x30 bytes: s16 +4 x, +12 y, +14 and +16 a sprite's size, +18 cells; u32 +24 its first texture, +28 its map.
  A map has a s8 per cell, below 0: none. A texture is 6 bytes: u, v, CLUT, page. A full turn is 6144 pixels.

The disc has only three-letter codes: the converter's names are the places the pictures show.

## Hit effects

0x800A0808 + id x 0x14 (the characters' sparks), 0x800A095C + i x 0x14 (five common ones; +0 u32 their LZ data in the
EXE): +0xA s16 1 = added to the screen, +0xC u16 [3] the tint (128 the whole), +0x12 u16 red and green exchanged. The
first frame's palette, tinted, serves them all; a colour gone black becomes 0x0400.

## Sound, music, movies

- VAB banks; the game always plays note 60, so a tone's rate is 44100 x 2^((60 - centre + fine / 128) / 12).
- 0x8001DFB0: u8 [2][14], the CD tracks of the two soundtracks: 11 arenas, the menus, two of the name entry.
- STR movies, 320 x 240, read at 150 sectors a second: a picture every 10 sectors (15 a second), in LOGO and NAMCO every
  5 (30). XA sound, 37800 Hz stereo, every eighth sector; it ends before the pictures. NAMCO has none.
- ALPH.KMZ: a KMD (LZ) of 40 letters without page and CLUT, drawn with NAME0.TIA's entry 2.
