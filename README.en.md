# Roundo

[简体中文](README.md)

## Build

Install stable Rust and Cargo, then run one of the following commands from the project root:

- Development build

```
cargo workspace-dev
```

- Release build

```
cargo workspace-release
```

- Build outputs are written to `target/debug/` or `target/release/` by default.
- The build script copies `assets/`, `mods/`, and `config/` into the corresponding build output directory without overwriting existing configuration.
