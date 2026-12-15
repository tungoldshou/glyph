# Glyph

<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" height="128" alt="Glyph">
</p>

<p align="center">一款本地、离线、加密的密码与运维资产管理器。</p>

---

## 核心特性

- **本地加密金库**：SQLCipher 整库加密 + 字段级 ChaCha20-Poly1305（AAD 绑定）+ Argon2id 密钥派生，全程离线，不上传任何数据。
- **运维资产管理**：支持平台（`login`）、服务器（`server`）、数据库（`database`）、安全笔记（`secure_note`）、其他（`other`）5 类资产；自由标签（Tags）分类；服务器/数据库结构化字段（主机、端口、引擎、库名、SSH 私钥）；一键安全复制 CLI 命令与 DSN 连接串（Shell 元字符自动转义）。
- **运维交接导出**：将选中条目导出为离线加密 HTML 包、Markdown 或 CSV；加密 HTML 可在另一台设备通过临时口令导入还原。
- **应用内签名自动更新**：基于 Tauri v2 的 `tauri-plugin-updater` + `tauri-plugin-process`，检查更新、下载进度、安装并重启，更新包使用 Ed25519 签名校验。

### 配置自动更新签名

```bash
# 1) 生成密钥对（公钥写入 src-tauri/tauri.conf.json → plugins.updater.pubkey）
./scripts/setup-updater-key.sh

# 2) 把 ~/.tauri/glyph.key 内容与口令分别存入 GitHub Secrets：
#    TAURI_SIGNING_PRIVATE_KEY / TAURI_SIGNING_PRIVATE_KEY_PASSWORD

# 3) 打 tag 并推送即可触发 GitHub Release（自动构建并发布更新）
git tag v0.2.0 && git push --tags
```

## 技术栈

| 层级 | 技术 |
|------|------|
| 框架 | Tauri v2 |
| 后端 | Rust + SQLx (SQLCipher / SQLite) |
| 前端 | React 19 + TypeScript + Vite |
| 样式 | Tailwind CSS v4 |
| 加密 | SQLCipher + ChaCha20-Poly1305 + Argon2id |
| 状态 | Zustand |

## 开发

```bash
npm install
npm run tauri dev       # 开发
npm run tauri build     # 打包
```

测试（Rust 单元测试 + 集成测试）：

```bash
cd src-tauri && cargo test
```

## 数据位置

macOS: `~/Library/Application Support/com.glyph.app/glyph.db`

第一次启动如果检测到旧版本 `com.zc.rustvault` 目录，会自动把数据库与备份复制过来，并在 `~/Documents/Glyph-Migration-Backup-<时间戳>/` 留一份安全快照。原文件保留不动。

## 许可证

MIT
