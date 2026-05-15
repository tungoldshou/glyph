# Glyph

<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" height="128" alt="Glyph">
</p>

<p align="center">一款本地、离线、加密的密码管理器。</p>

---

## 技术栈

| 层级 | 技术 |
|------|------|
| 框架 | Tauri v2 |
| 后端 | Rust + SQLx (SQLite) |
| 前端 | React 19 + TypeScript + Vite |
| 样式 | Tailwind CSS v4 |
| 加密 | ChaCha20-Poly1305 + Argon2 |
| 状态 | Zustand |

## 开发

```bash
npm install
npm run tauri dev       # 开发
npm run tauri build     # 打包
```

Rust 测试：

```bash
cd src-tauri && cargo test
```

## 数据位置

macOS: `~/Library/Application Support/com.glyph.app/glyph.db`

第一次启动如果检测到旧版本 `com.zc.rustvault` 目录，会自动把数据库与备份复制过来，并在 `~/Documents/Glyph-Migration-Backup-<时间戳>/` 留一份安全快照。原文件保留不动。

## 许可证

MIT
