# The converter and its tools

## `t1_convert`

```sh
t1_convert "Tekken (USA).cue" [assets_t1] [characters,stages,media] [--jobs N]     # the viewer's files
t1_convert export_characters DISC OUTDIR [id,...] [--jobs N]                       # one module
t1_convert export_stages DISC OUTDIR [stage,...] [--jobs N]
t1_convert export_media DISC OUTDIR [sfx,music,video,pictures,models] [--jobs N]
```

| Module (`src/`) | Output |
|---|---|
| `export_characters` | `characters/t1_char_NN.glb`: the skinned model with its cords, every motion at 60 frames a second (`extras`: its frames, and the numbers of the moves that play it) |
| `export_stages` | `stages/t1_stage_NN.glb`: the floor, the panorama's layers, the sky's gradients |
| `export_media` | `media/`: `sfx/BANK/NN.wav`, `music/trackNN.flac`, `video/NAME.avi` (Motion-JPEG) with `NAME.flac`, `pictures/SET/*.png` (the menus, the arenas flat, the hit effects: a frame per game frame, side by side), `models/letters.glb` |
| `convert_all` | the three above, and what they share: the threads, the indexes, the command line |
| `kmd`, `anim`, `cords` | the models and their atlas; the motions; the swinging strands |
| `exe` | the program's tables and the names |
| `ps1`, `math`, `glb` | LZ, arc, TIM, VRAM, VAB; the transforms into glTF's axes; the glTF writer |

Each folder has an `index.json`; a run of some characters, stages or media parts keeps the others' entries. Character
ids: 0 to 16 the first costumes, 17 to 33 the second, 34 Devil.

One unit of a model is a metre, y up; a character faces +z. Geometry, texels and sounds are the disc's; textures are
nearest-neighbour. The movies' pictures are decoded and compressed again (JPEG, quality 95).

## Working on it

`sh check.sh commit` (the pre-commit hook): `cargo fmt`, clippy with warnings as errors, the tests; `sh check.sh push`
(the pre-push hook) adds `cargo deny`. The hooks install themselves on the first `cargo test` in a git checkout.

The output has the same bytes whatever `--jobs` is. The sines and the rest come from the pinned `libm` crate.

`T1_ORACLE=FILE,...` lets `anim`'s test compare every pose with the game's own decoder (0x800504C8). A file is a list
of {u32 length, a motion, its frames x 57 s16}, made by running that routine in a MIPS interpreter; without the
variable the test does nothing. Last checked: all 321,216 poses of the 35 characters and the shared motions.

## Viewer

```sh
cargo install --git https://github.com/openkumite/ok_converter_common      # serve
ln -s ../assets_t1/characters viewer/models
ln -s ../assets_t1/stages viewer/stages
ln -s ../assets_t1/media viewer/media
serve 8768 viewer      # http://127.0.0.1:8768
```

The links are not in git. The page needs no network: three.js is in `viewer/vendor/`.

## Known gaps

- The arenas' moving parts (water and the like) and the characters' shadow models are not converted.
- The cords follow a port of the game's own step, which has not been compared with the game running.
- The motions' names come from the joint that strikes: the disc has no move names.
