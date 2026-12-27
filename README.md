# ok_tekken1_converter

Converts your own Tekken disc (PlayStation, USA, SLUS-00006) into open formats: the 35 character models with every
motion and the 11 arenas as glTF, the sounds as WAV, the music as FLAC, the movies as AVI and FLAC, the pictures and
hit effects as PNG; with a browser viewer for all of it. One of the converters of OpenKumite (an open-source 3D
fighting game engine, a separate project).

> **Unofficial.** ok_tekken1_converter is not affiliated with, endorsed or sponsored by Bandai Namco Entertainment.
> TEKKEN is a trademark of Bandai Namco Entertainment Inc.; PlayStation is a trademark of Sony Interactive
> Entertainment. This repository contains no game data: you need your own legally obtained copy, which the
> converter reads on your computer. Do not ask for, or share, disc images or converted files.

## Use

```sh
cargo build --release
target/release/t1_convert "Tekken (USA).cue"        # into assets_t1/ (about 610 MB)
```

The disc image is in any format ok_converter_common's `disc` module reads: a `.cue` with its `.bin` files, `.chd`,
`.ccd`/`.img`, `.mds`/`.mdf`, `.ecm`, a popstation `EBOOT.PBP`, or an `.iso`; or any of them in an archive (`.zip`,
`.7z`, `.tar`, `.gz`, `.xz`, `.zst`: unpacked into a temporary file first). An `.iso` keeps only each sector's 2048
bytes of data and no CD audio: no music and no movies come from it.

No other program is needed (no ffmpeg). The viewer and the single modules are in
[docs/converter.md](docs/converter.md).

## The library

`convert_all::run(ctx, src, what)`: the parts `what` (`convert_all::PARTS`) of a disc (`ps1::Source`) into `ctx.out`,
any `Vfs` of ok_converter_common, on `ctx.jobs` threads. The output does not depend on their number. OpenKumite does
not use it yet: there is no pack, and no install of these fighters into the game.

## Repository

| | |
|---|---|
| `src/` | the converter; `src/main.rs`: `t1_convert` |
| `viewer/` | a browser viewer for the converted characters, stages and media |
| `docs/converter.md` | the modules, the tool, the output, the viewer, how to check a change |
| `docs/reference/` | the reference notes: the original game and its formats |

It depends on [ok_converter_common](https://github.com/openkumite/ok_converter_common). `sh check.sh` runs the checks.

## Releases

A tag `vX.Y.Z` (Cargo.toml's version; only organisation admins push `v*` tags) publishes a release: `t1_convert` for Linux (amd64, arm64), Windows and macOS
(universal), with SHA256SUMS (`.github/workflows/release.yml`). `main` takes pull requests only, its CI passing;
Dependabot opens one grouped pull request a week.

## License

MIT ([LICENSE](LICENSE)). Third-party work: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
