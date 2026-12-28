# Glyph

<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" height="128" alt="Glyph">
</p>

<p align="center">一款本地、离线、加密的密码与运维资产管理器。</p>

---

## 核心特性

- **本地加密金库**：SQLCipher 整库加密 + 字段级 ChaCha20-Poly1305（AAD 绑定）+ Argon2id 密钥派生，全程离线，不上传任何数据。
- **运维资产管理**：5 类固定二级分类——登录信息（`login`）、服务器（`server`）、数据库（`database`）、安全笔记（`secure_note`）、其他（`other`）；自由标签（Tags）分类；服务器/数据库结构化字段（主机、端口、引擎、库名、SSH 私钥）；一键安全复制 CLI 命令与 DSN 连接串（Shell 元字符自动转义）。
- **项目分组与移动**：条目归属一级项目（默认项目 `default`，项目名同样加密存储）；支持创建、重命名、删除项目（删除项目会软删除其下全部条目），拖拽条目或选中多条后批量移动到其他项目。
- **登录与恢复**：首次启动在登录屏设置主密码，已有金库则登录解锁；登录后如检测到旧版密钥盐会自动升级到现代 v3 自校准 Argon2id 盐；忘记密码时可在登录屏「从备份恢复」中使用应用备份恢复金库。
- **运维交接导出**：将选中条目导出为离线加密 HTML 包、Markdown 或 CSV；Markdown/CSV 为明文导出，导出前需再次输入主密码验证；加密 HTML 需设置至少 8 位临时口令，可在另一台设备通过该口令导入还原。
- **应用内签名自动更新**：基于 Tauri v2 的 `tauri-plugin-updater` + `tauri-plugin-process`，检查更新、下载进度、安装并重启，更新包使用 Ed25519 签名校验。

### 配置自动更新签名

```bash
# 1) 生成密钥对并打印公钥（脚本只打印，不会自动写入；需手动粘贴到
#    src-tauri/tauri.conf.json → plugins.updater.pubkey）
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
