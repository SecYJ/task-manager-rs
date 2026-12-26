# Task Manager

A fast, dark replacement for the Windows Task Manager, for Windows 10 and 11. Written in Rust with GPUI 0.3.

Run `dist/task-manager.exe`. It needs no installation. Settings and app history are in `%LOCALAPPDATA%\TaskManager`.

## Build

The compiler, the linker and the crates are in `.toolchain`, so nothing has to be installed. In Git Bash:

```sh
. ./env.sh
cargo build --release
cargo test --release
```

- `shaders/*.cso` are GPUI's shaders, compiled ahead of time. After a change of the GPUI version, run `tools/compile_shaders.py` again.
- `assets/app.ico` is drawn by `tools/make_icon.py`.
- `--features drive` builds a copy for tests. It stays beside the screen and plays the keys and clicks from the file in `TASK_MANAGER_DRIVE` (see `src/drive.rs`).
- With `TASK_MANAGER_MEASURE=<file>`, the app writes the milliseconds until its first picture and the number of processes in it.

## Code

- `src/sys` reads and changes Windows: processes, load, services, startup apps, users. It runs on its own thread.
- `src/ui` draws the pages. `root.rs` has the window, the tabs and all shortcuts.
- `src/i18n.rs` has the Chinese interface, `src/names.rs` the Chinese names of Windows programs and services. A test fails when a text has no translation.

## Without administrator rights

Windows does not tell normal programs how much network each process uses, and gives disk use only as a sum that includes the cache. The app shows "–" for the network and an estimate for the disk, and says so. *Settings → Restart as administrator* gives exact numbers.
