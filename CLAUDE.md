# CLAUDE.md

本文件为 Claude Code (claude.ai/code) 在此仓库中工作时提供指引。

## 项目概览

Glyph 是一个安全、离线、跨平台的本地密码管理器：

- **后端**：Rust + Tauri v2 + SQLx (SQLite)
- **前端**：React 19 + TypeScript + Vite 7
- **样式**：Tailwind CSS v4（PostCSS 模式，**没有** `tailwind.config.js`）
- **状态**：Zustand + persist 中间件
- **加密**：SQLCipher 整库加密 + 字段级 ChaCha20-Poly1305（AAD 绑定）+ Argon2id（v3 自校准盐）+ `ZeroizeOnDrop`

## 常用命令

```bash
# 安装依赖
npm install

# 开发模式（启动 Vite + Tauri 外壳）
npm run tauri dev

# 生产构建（先编译前端再打包 Tauri）
npm run tauri build

# 仅前端 Vite 开发服务器（不会启动 Tauri 外壳，IPC 调用都会失败）
npm run dev

# 前端类型检查（不输出文件）
npx tsc --noEmit
```

```bash
# Rust 相关命令（在 src-tauri/ 目录下执行）
cargo check                       # 仅检查编译
cargo test                        # 运行全部测试
cargo test test_encrypt_decrypt   # 运行单个测试
cargo test encryption             # 按模式匹配
cargo clippy                      # lint
cargo fmt                         # 格式化
```

前端没有配置独立的测试运行器——只有 Rust 端测试：单元测试位于 `src-tauri/src/encryption_tests.rs`，集成测试位于 `src-tauri/tests/`（覆盖 SQLCipher 迁移、rekey 原子性、备份/恢复、CSV 导入、权限、登录检查等）。

## 目录结构

```
glyph/
├── src/                      # React 前端
│   ├── components/           # UI 组件（含 ui/ 基础组件；TagInput, HandoverExport, UpdateBanner）
│   ├── pages/                # Login, Dashboard
│   ├── store/                # Zustand 状态 (index.ts)
│   ├── hooks/                # 自定义 hooks (useAutoLock, useAutoBackup, useUpdater)
│   ├── lib/                  # 工具 (i18n.ts, password.ts, ops.ts, utils.ts)
│   └── layout/               # 布局组件
├── src-tauri/                # Rust 后端
│   ├── src/
│   │   ├── lib.rs            # Tauri 应用入口、命令注册、插件初始化
│   │   ├── commands/         # 领域拆分的 Tauri 命令
│   │   │   ├── mod.rs        # VaultEntry / EntryInput 等 IPC 结构体与 tags 编解码
│   │   │   ├── auth.rs       # 初始化、注册、登录、登出、心跳、自动锁定
│   │   │   ├── entries.rs    # 读取、回收站、收藏、批量更新
│   │   │   ├── entry_writes.rs # 条目写入唯一路径 insert_entry_row
│   │   │   ├── import_export.rs # CSV 导出/预览/导入
│   │   │   └── master_password.rs # 修改主密码
│   │   ├── rekey.rs          # 全库重加密（reencrypt_vault）与密钥迁移
│   │   ├── encryption.rs     # SQLCipher 密钥/字段级 ChaCha20 + AAD + Argon2id v3 自校准
│   │   ├── encryption_tests.rs # 加密单元测试
│   │   ├── database.rs       # SQLCipher 加密连接池（登录时惰性打开）
│   │   ├── state.rs          # AppState（ZeroizeOnDrop 内存密钥 + 活跃时间）
│   │   ├── errors.rs         # 统一错误脱敏
│   │   ├── handover.rs       # 交接导出/加密 HTML 导入
│   │   └── backup.rs         # 备份/恢复命令
│   ├── tests/                # 集成测试（SQLCipher 迁移、rekey 原子性、备份、权限等）
│   └── migrations/           # SQLx 迁移脚本
└── package.json
```

## 架构

React 前端 (`src/`) 与 Rust 后端 (`src-tauri/src/`) 之间的边界是 **Tauri IPC 通道**：所有数据访问都通过 `invoke("command_name", { args })` 完成。

### 后端（Rust / Tauri v2）

- `lib.rs`——Tauri 应用入口。启动时只 `manage(AppState::new())` 与空的 `DbState::new()`，并初始化 updater/process 等插件；`setup` 只负责准备数据目录，**不打开数据库连接池**。SQLCipher 需要先拿到密钥才能读库，因此连接池在 `login` 成功后惰性打开。
- `state.rs`——`AppState` 持有 `Mutex<Option<EncryptionKey>>` 与 `last_activity`。密钥类型 `EncryptionKey` 派生 `ZeroizeOnDrop`，离开作用域自动清零。`key` 为 `None` 表示金库已锁定；敏感命令必须先克隆密钥，遇到 `None` 直接返回 "Unauthorized"。
- `database.rs`——SQLCipher 整库加密（`libsqlite3-sys` 启用 `bundled-sqlcipher-vendored-openssl`），连接池通过 `open_encrypted_pool` 在登录时按主密码 `PRAGMA key` 打开；`DbState::get()` 在未登录时返回 "Unauthorized"。启动时还会检测旧版明文 SQLite 文件并迁移为加密库，按编号顺序运行 `src-tauri/migrations/` 下的迁移脚本，并收紧数据库与备份目录权限。
- `commands/`——按领域拆分的命令模块（`auth.rs`、`entries.rs`、`entry_writes.rs`、`import_export.rs`、`master_password.rs`），由 `mod.rs` 统一 re-export 并定义 `VaultEntry` / `VaultEntryDetail` / `EntryInput` / `BatchUpdateInput` 等 IPC 结构体。
- `entry_writes.rs`——条目写入的唯一路径 `insert_entry_row`，负责在落盘前对每个字段做 AAD 绑定加密。
- `rekey.rs`——`reencrypt_vault` 负责主密码变更/密钥迁移时的全库重加密，配合 `atomic_change_master_password` 保证原子性。
- `encryption.rs`——两层加密：① SQLCipher 整库加密；② 字段级 ChaCha20-Poly1305，AEAD 的 AAD 为 `entry_id|field`（如 `entry_aad(id, "password")`），密文被搬到其他条目/字段会认证失败。密钥由 Argon2id 从主密码 + salt 派生；v3 salt 内联自校准参数 `v3:m=<KiB>,t=<iters>:<base64>`，兼容旧版 v1/v2 salt。所有敏感字段（密码、备注、TOTP 密钥、tags、host/port/db_*、SSH 私钥等）落盘前加密。
- `errors.rs`——集中脱敏 SQLx/IO/加密错误，只向前端返回稳定错误码（如 `DatabaseError`），完整错误写 stderr。
- `handover.rs`——交接导出（离线加密 HTML / Markdown / CSV）与加密 HTML 导入。
- `backup.rs`——手动 + 自动备份相关命令。恢复操作会直接覆盖现存数据库文件（先校验暂存副本再原子换入）。
- 命令注册：每个新增的 `#[tauri::command]` 都必须加进 `lib.rs` 里的 `tauri::generate_handler![...]` 列表，否则前端 `invoke` 会在运行时报 "command not found"。

### 前端（React 19 + TypeScript + Vite 7）

- `pages/Login.tsx`——调用 `is_initialized`，然后视情况调用 `register_user`（首次启动）或 `login`。成功后后端把派生密钥存入 `AppState`，前端把 `useAppStore.setAuthenticated(true)` 置位。
- `pages/Dashboard.tsx`——解锁后的主壳层，承载列表、详情、设置、新建流程。
- `store/index.ts`——单一 Zustand store（认证状态、语言、主题、视图模式等），用 `persist` 中间件持久化。**加密密钥永远不会出现在这里**——只有后端持有。
- `hooks/useAutoLock.ts`——空闲计时器，到时调用 `logout` 清掉 `AppState` 中的密钥。
- `hooks/useAutoBackup.ts`——登录时与每 30 分钟自动调用 `create_backup`。
- `hooks/useUpdater.ts`——基于 `@tauri-apps/plugin-updater` + `plugin-process` 的更新检查、下载进度、安装与重启状态机。
- `components/TagInput.tsx`——自由标签输入（规范化、去重、回车/逗号分隔）。
- `components/HandoverExport.tsx`——交接导出向导（筛选、格式、字段开关、口令确认）。
- `components/UpdateBanner.tsx`——应用内更新提示与进度展示。
- `lib/ops.ts`——运维资产分类（`login` / `server` / `database` / `secure_note` / `other`）、数据库引擎列表与默认端口、Shell/DSN 安全复制格式化。
- `lib/i18n.ts`——中/英文翻译，语言选项存在 Zustand store。

### 加密字段的数据流

1. 前端通过 `invoke("create_entry", { passwordClear })` 发送明文——注意 camelCase 参数对应 Rust 端的 `password_clear`。
2. 后端从 `AppState.key`（Mutex）取出密钥——金库已锁定时直接返回错误；同时 `DbState::get()` 拿到已解密的 SQLCipher 连接池。
3. 写入统一走 `entry_writes::insert_entry_row`，每个字段用 `encryption::maybe_encrypt(plaintext, &key, &encryption::entry_aad(id, field))`（或 `encrypt_required`）产出带 AAD 绑定的密文。
4. 读取时后端用对应 `entry_id|field` 的 AAD 先解密再序列化回前端——所以 `get_entry` 返回的是明文，**绝不要把完整条目对象写进日志**。

### 运维（Ops）资产能力

- **5 类资产**：`login`、`server`、`database`、`secure_note`、`other`。
- **自由标签**：`tags` 以 JSON 数组加密存储（`encode_tags` / `decode_tags` 兼容旧分号/逗号分隔明文）。
- **结构化字段**：`host`、`port`、`db_engine`、`db_name`、`encrypted_ssh_key`，全部在应用层加密落盘；前端 `lib/ops.ts` 负责 CLI/DSN 安全复制（Shell 元字符转义）。
- **批量更新**：`batch_update_entries` 支持按 ID 批量增删标签、修改分类。
- **交接导出**：支持离线加密 HTML、Markdown、CSV；加密 HTML 可通过导入流程还原（需临时口令）。
- **应用内自动更新**：Tauri v2 签名更新（`tauri-plugin-updater` + `tauri-plugin-process`），发布由 `.github/workflows/release.yml` 在推送 `v*` tag 时触发。

### 软删除模型

`entries` 表有 `deleted_at` 列。`delete_entry` 把它置位；`get_entries` 过滤掉已删除行；`get_trash_entries` 返回已删除行；`permanent_delete_entry` 才是真正的 `DELETE`。**不要给任何面向用户的功能写硬删除**。

## 代码风格

### TypeScript / React

**Import 顺序**：

1. React / hooks (`import { useEffect, useState } from "react"`)
2. Tauri API (`import { invoke } from "@tauri-apps/api/core"`)
3. UI 组件 (`import { Button } from "@/components/ui/button"`)
4. 图标 (`import { Loader2, Copy } from "lucide-react"`)
5. 第三方库 (`import { motion } from "framer-motion"`)
6. 本地模块 (`import { useAppStore } from "../store"`)
7. 类型放最后

**路径别名**：使用 `@/` 作为 src 相对路径：

```typescript
import { cn } from "@/lib/utils"
import { Button } from "@/components/ui/button"
```

**组件写法**：

```typescript
interface EntryDetailProps {
    id: string;
    onBack: () => void;
}

export default function EntryDetail({ id, onBack }: EntryDetailProps) {
    const [loading, setLoading] = useState(true);
    // ...
}
```

**状态管理**——Zustand store 位于 `src/store/index.ts`：

```typescript
const language = useAppStore((state) => state.language);
const setAuthenticated = useAppStore((state) => state.setAuthenticated);
```

**Tauri 命令调用**：

```typescript
const result = await invoke<boolean>("is_initialized");
await invoke("create_entry", { title, username, passwordClear: password });
```

**样式**——使用 Tailwind 类配合 `cn()` 工具：

```typescript
import { cn } from "@/lib/utils";
<div className={cn("base-classes", condition && "conditional-class")} />
```

### Rust

**错误处理**——Tauri 命令统一返回 `Result<T, String>`：

```rust
#[tauri::command]
pub async fn get_entry(id: String, db: State<'_, DbState>) -> Result<VaultEntry, String> {
    sqlx::query(...)
        .fetch_one(&db.pool)
        .await
        .map_err(|e| e.to_string())?
}
```

**状态访问**——立刻把密钥从 mutex 中克隆出来：

```rust
let key = {
    let guard = state.key.lock().unwrap();
    guard.clone().ok_or("Unauthorized")?
};
```

**结构体定义**——派生 serde + sqlx 相关 trait：

```rust
#[derive(serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    // ...
}
```

**模块组织**：

- `mod` 声明放在 `lib.rs`
- 测试放在独立的 `*_tests.rs` 文件并加上 `#[cfg(test)]`
- 命令在 `lib.rs` 里通过 `tauri::generate_handler![]` 注册

**命名**：

- 函数、变量、模块用 `snake_case`
- 类型与结构体用 `PascalCase`
- 常量用 `SCREAMING_SNAKE_CASE`

## 数据库写法

**SQLx 查询**——使用裸 SQL 与 `?` 占位符：

```rust
sqlx::query("SELECT id, title FROM entries WHERE deleted_at IS NULL")
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

sqlx::query("INSERT INTO entries (id, title) VALUES (?, ?)")
    .bind(&id)
    .bind(&title)
    .execute(&db.pool)
    .await
    .map_err(|e| e.to_string())?;
```

**迁移**——位于 `src-tauri/migrations/`，启动时自动运行。**只能追加**，命名为 `YYYYMMDDHHMMSS_name.sql`，不要修改已有迁移。

## 加密写法

**错误处理（新命令）**——使用 `errors.rs` 的脱敏助手，不要把底层 SQL/路径细节直接返回前端：

```rust
.map_err(crate::errors::redact_db)?
```

**绝不存储明文**——新写入的字段一律走 AAD 绑定加密（`entry_aad(entry_id, field)`）：

```rust
let aad = encryption::entry_aad(&id, "password");
let encrypted_password = encryption::encrypt_required(&password_clear, &key, &aad)?;
let decrypted = encryption::decrypt_required(&encrypted_data, &key, &aad)?;
```

`encrypt` / `decrypt` 仅保留用于读取旧版无 AAD 密文，不要用于新写入。

**密钥派生**——从主密码 + salt 派生（Argon2id；新盐为 v3 自校准格式）：

```rust
let key = encryption::derive_key(&password, &key_salt)?;  // 返回 [u8; 32]
```

**整库加密**——SQLCipher 连接池只在登录后通过 `database::open_encrypted_pool(&db_path, &password, ...)` 打开，主密码同时作为 SQLCipher 口令；登出时关闭连接池并清空 `AppState` 密钥（`ZeroizeOnDrop`）。

## 测试

Rust 单元测试（位于 `encryption_tests.rs`）与集成测试（位于 `src-tauri/tests/`）：

```rust
#[test]
fn test_encrypt_decrypt() {
    let key = encryption::derive_key("password", "salt");
    let encrypted = encryption::encrypt("secret", &key).unwrap();
    let decrypted = encryption::decrypt(&encrypted, &key).unwrap();
    assert_eq!(decrypted, "secret");
}
```

运行：`cd src-tauri && cargo test`（同时覆盖单元测试与 `tests/` 集成测试）

## 容易踩的坑

- 前端有类似 `password.ts` 这样的工具用于 **生成** 密码，但是 **只有 Rust 端能接触加密密钥**。不要把加密逻辑挪到 JS 里。
- **剪贴板自动清除**：用户可在 Settings 选 10s/30s/60s/2min/Never；store 字段是 `clipboardClearDuration` (ms)，0 = Never。新增任何复制动作要读这个值并 `> 0` 才计时清空，不要硬编码秒数。
- **认证状态检查**：在敏感操作前要检查 `state.key.lock().unwrap().is_none()`，并通过 `DbState::get()` 确认 SQLCipher 连接池已打开（未登录返回 "Unauthorized"）。
- **新增加密列必须同步两处**（踩过坑）：每次给 `entries` 表新增需要加密的列，**必须同时更新 `rekey.rs::reencrypt_vault` 和 `commands/entry_writes.rs::insert_entry_row`**，否则改主密码后旧密文无法解密、或新条目写入缺字段。别忘了 `entries.rs` 的读取/解密路径与 `EntryInput`/`VaultEntry` 结构体。
- **AAD 必须一致**：字段级加密的 AAD 固定为 `entry_id|field`（`encryption::entry_aad`）。加密与解密、rekey 三处必须使用完全相同的 `field` 名（如 `ssh_key` 对应数据库列 `encrypted_ssh_key`），否则认证失败。
- **SQLCipher 整库加密**：不要绕过 `open_encrypted_pool` 自行 `SqlitePool::connect`；数据库文件在磁盘上整体加密，同时字段级加密仍然保留（纵深防御）。
- **更新签名**：`src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 必须与 `scripts/setup-updater-key.sh` 生成的公钥一致；私钥与口令只放 GitHub Secrets（`TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`），**绝不要提交到仓库**。
- **软删除**：使用 `deleted_at` 列，不要真删。
- **Tauri 命令命名**：Rust 端 `snake_case` 会映射到前端 `camelCase`。常见 bug 是 JS 那边写 `invoke("create_entry", { password_clear: ... })`，结果 Rust 端拿到 `undefined`。
- **Tauri camelCase 转换不递归进 struct**（踩过两次了）：上一条的自动转换**只作用于命令的顶层参数名**。如果你把多个参数收敛成 `payload: SomeStruct`，前端继续传 camelCase 字段，那么 struct 里的字段名必须用 `#[serde(rename_all = "camelCase")]` 标注，否则 runtime 会报 `missing field 'foo_bar'`。`cargo check / test` 和 `tsc` 都抓不到，**只有实跑才暴露**——所以 IPC 契约一旦改，请实操一遍相关流程，别只看绿勾。参考 commit `6efa620`。
- **Tauri 异步**：使用 SQLx 时，命令必须是 `async`。
- **Tailwind v4**：本项目用的是 PostCSS 模式，**没有 `tailwind.config.js`**。token、主题、扫描路径都由 `postcss.config.js` 加上 `src/index.css` 里的 `@import "tailwindcss"` 决定。别去新建 config 文件，要扩展请用 CSS 的 `@theme` 块。
- **ACL 权限**：fs 与 dialog 插件受 `src-tauri/capabilities/*.json` 的 ACL 限制。新增文件系统相关命令时要把路径加进白名单，否则会报 ACL 错误（参考 commit `668ef40` 中备份导出的修复案例）。

## 新增功能流程

### 新增 Tauri 命令

1. 在 `src-tauri/src/commands/` 对应领域模块（或新模块，并在 `commands/mod.rs` 声明与 re-export）中加上带 `#[tauri::command]` 的函数
2. 在 `lib.rs` 的 `invoke_handler(tauri::generate_handler![...])` 中注册
3. 前端调用：`invoke("command_name", { args })`

### 新增 React 组件

1. 在 `src/components/` 中创建
2. 复用 `src/components/ui/` 里的基础 UI 组件
3. 沿用现有的状态、loading、错误处理模式

### 新增数据库字段

1. 在 `src-tauri/migrations/` 中新增迁移文件（只能追加）
2. 更新 `commands/mod.rs` 中的 `VaultEntry` / `VaultEntryDetail` / `EntryInput` 等结构体
3. 若为加密字段：同步更新 `entry_writes.rs::insert_entry_row`、`entries.rs` 读写路径与 `rekey.rs::reencrypt_vault`
4. 更新前端 `store/index.ts` 里的类型及 `components/` 相关表单/展示
