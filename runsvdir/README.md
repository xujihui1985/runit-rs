# runsvdir (Rust)

A Rust rewrite of runit's `runsvdir` control loop that keeps the service discovery and child reaping logic while avoiding any foreign-function interface usage.

## Building

```sh
cd rust/runsvdir
cargo build
```

## Usage

```sh
cargo run -- [-P] <services-dir> [log-file]
```

- `-P` asks the helper to run each `runsv` instance inside a new session by shelling out to the `setsid(1)` command when it is available.
- `services-dir` points at the directory that contains the service subdirectories (the same layout runsvdir expects).
- `log-file`, if provided, is an absolute or relative file path where human-readable log lines are appended; omit it to log to standard error.

## Notes & limitations

- Minimal POSIX signal handlers are installed (`SIGTERM`, `SIGINT`, `SIGHUP`) via direct libc calls so the supervisor exits with the same semantics as the C version (HUP triggers a restart exit code of 111).
- When a service directory disappears, `kill -TERM` is invoked via the system `kill(1)` command to notify the corresponding `runsv` process, mirroring the original behavior without relying on additional crates.
- The current implementation focuses on Linux/Unix semantics (device/inode IDs are read via `MetadataExt`).
