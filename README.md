# RustyManager

A Windows 11 app, written in Rust, that lives next to the clock and looks after the PC: cleans files, frees memory, manages processes and startup apps, uninstalls programs, and gathers the protection and tools of Windows in one place. One `.exe`, no installer, no telemetry.

- [What Microsoft PC Manager does](docs/PC-MANAGER.md)
- [Plan](docs/PLAN.md)

## Build

Rust with the `stable-x86_64-pc-windows-gnullvm` toolchain and [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw). In Git Bash:

```sh
. ./env.sh
cargo build --release --locked
cargo test --locked
```

## License

MIT
