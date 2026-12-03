# Roundo

[English](README.en.md)

## 构建

安装 Rust (stable) 和 Cargo，然后在项目根目录运行：

- dev build

```
cargo workspace-dev
```

- release build

```
cargo workspace-release
```

- 默认产物位于 `target/debug/` 或 `target/release/`。
- 构建脚本会拷贝 `assets/`、`mods/` 和 `config/` 至对应构建目录，不会覆盖已有配置。
