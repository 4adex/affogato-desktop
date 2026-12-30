# Development

Rust and [GPUI](https://www.gpui.rs). The app is one binary; without a command it opens the window, and with `add` or `list` it is the command-line tool.

## Run it

Needs a current stable Rust, a C compiler, and the development packages for xcb, xkbcommon, Wayland and fontconfig. The full list for Ubuntu is in [`packaging/Dockerfile.ubuntu22`](../packaging/Dockerfile.ubuntu22).

```sh
AFFOGATO_DATA_DIR=$(mktemp -d) cargo run
```

`AFFOGATO_DATA_DIR` keeps your own tasks out of it. `AFFOGATO_LOG=1` prints more.

## Check it

```sh
cargo fmt --check && cargo clippy --all-targets && cargo test
```

- `tests/retrieval.rs` measures how well notes find their threads and people.
- `tests/model.rs` tries a real model on 23 made-up notes. It costs a little, so it only runs when asked; the file says how.

## Package it

`packaging/package.sh` builds in an Ubuntu 22.04 container, so the result runs on that and newer, and leaves a `.deb` and a `.tar.gz` in `dist/`. It needs Docker and `dpkg-deb`.

## Where things are

| Path | What |
|---|---|
| `src/store.rs`, `src/store/` | SQLite, migrations, task notes as Markdown files |
| `src/scheduler.rs` | Ranking, What now, weekly goals |
| `src/context.rs`, `src/search.rs`, `src/meaning.rs` | Threads and people, and finding which ones a note is about |
| `src/ai/` | Model providers, prompts, and checks on what comes back |
| `src/ui/`, `src/input.rs` | The window |
| `src/shell.rs` | The top bar icon, the single running copy, starting at login |
| `src/cli.rs` | `affogato add` and `affogato list` |

Rules that hold everywhere: the model only suggests; whatever is accepted can be undone; database changes only add, after a backup.
