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

> 以下为节选示例，非完整清单；以仓库实际文件为准。

```
glyph/
├── src/                      # React 前端
│   ├── components/           # UI 组件（含 ui/ 基础组件；CategorySelector, CreateEntry, EntryDetail, ErrorBoundary, HandoverExport, PasswordGenerator, Settings, TagInput, UpdateBanner）
│   ├── pages/                # Login, Dashboard
│   ├── store/                # Zustand 状态 (index.ts)
│   ├── hooks/                # 自定义 hooks (useAutoLock, useAutoBackup, useCapsLock, useUpdater)
│   ├── lib/                  # 工具 (avatar.ts, backup.ts, clipboard.ts, i18n.ts, ops.ts, password.ts, projects.ts, utils.ts)
│   ├── App.tsx / main.tsx    # 根组件与入口
│   ├── index.css             # Tailwind v4 入口与 @theme
│   └── assets/
├── src-tauri/                # Rust 后端
│   ├── src/
│   │   ├── lib.rs            # Tauri 应用入口、命令注册、插件初始化
│   │   ├── commands/         # 领域拆分的 Tauri 命令
│   │   │   ├── mod.rs        # VaultEntry / EntryInput / Project / ProjectInput 等 IPC 结构体与 tags 编解码
│   │   │   ├── auth.rs       # 初始化、注册、登录、登出、心跳、自动锁定
│   │   │   ├── entries.rs    # 读取、写入、回收站、收藏、批量更新（AAD 字段加密）
│   │   │   ├── entry_writes.rs # 条目写入唯一落库路径 insert_entry_row（仅落库与时间戳）
│   │   │   ├── projects.rs   # 一级项目 CRUD（get/create/update/delete_project）
│   │   │   ├── import_export.rs # CSV 导出/预览/导入
│   │   │   └── master_password.rs # 修改主密码
│   │   ├── rekey.rs          # 全库重加密（reencrypt_vault）、密钥迁移与 KDF 升级
│   │   ├── encryption.rs     # SQLCipher 密钥/字段级 ChaCha20 + AAD + Argon2id v3 自校准
│   │   ├── encryption_tests.rs # 加密单元测试
│   │   ├── database.rs       # SQLCipher 加密连接池（登录时惰性打开）、明文库迁移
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

- `lib.rs`——Tauri 应用入口。启动时只 `manage(AppState::new())` 与空的 `DbState::new()`，并初始化 opener/dialog/fs/clipboard/process/updater 等插件；`setup` 只调用 `database::ensure_data_dir(&handle)` 准备数据目录（失败只写 stderr），**不打开数据库连接池、也不运行迁移**。SQLCipher 需要先拿到密钥才能读库，因此连接池在 `register_user`/`login` 时惰性打开。
- `state.rs`——`AppState` 持有 `Mutex<Option<EncryptionKey>>`（`key`）与 `Mutex<Option<Instant>>`（`last_activity`）。密钥类型 `EncryptionKey` 派生 `ZeroizeOnDrop`，离开作用域自动清零。`key` 为 `None` 表示金库已锁定；敏感命令应调用 `state.require_key()?`（无密钥返回 "Unauthorized"）或 `state.require_authenticated()?`（只检查解锁状态，不拷贝密钥），内部用 poison-safe 的 `lock_recover` 取锁，不要直接 `.lock().unwrap()`。锁定屏专用命令（如备份恢复）用 `state.require_locked()?`。
- `database.rs`——SQLCipher 整库加密（`libsqlite3-sys` 启用 `bundled-sqlcipher-vendored-openssl`）。`ensure_data_dir` 只负责创建应用数据目录、收紧数据库与备份目录权限，以及首次启动时从旧应用标识目录（`com.zc.rustvault` / `com.rustvault.app` / `com.tauri.dev`）复制数据库与备份（并在 `~/Documents/Glyph-Migration-Backup-<时间戳>/` 留安全快照）；**它不检测明文库、也不运行 migrations**。连接池在注册/登录时通过 `open_encrypted_pool` 按主密码（直接作为 SQLCipher 口令，内部由 SQLCipher 做 PBKDF2）`PRAGMA key` 打开，打开后执行 `sqlx::migrate!("./migrations").run(&pool)` 运行 `src-tauri/migrations/` 下的迁移脚本（`open_plaintext_pool` 打开明文库时同样会运行迁移）；`DbState::get()` 在未登录时返回 "Unauthorized"。旧版明文 SQLite 库的检测与迁移在 `commands/auth.rs::login` 中完成：`is_plaintext_sqlite` 检测文件头 → 校验主密码 → `migrate_plaintext_to_sqlcipher`（先留 `backups/glyph_pre_sqlcipher_*.db` 快照，再 `sqlcipher_export` 并原子换入）→ 重新打开加密池。
- `commands/`——按领域拆分的命令模块（`auth.rs`、`entries.rs`、`entry_writes.rs`、`projects.rs`、`import_export.rs`、`master_password.rs`），由 `mod.rs` 声明并统一 re-export，同时定义 `VaultEntry` / `VaultEntryDetail` / `EntryInput` / `BatchUpdateInput` / `Project` / `ProjectInput` 等 IPC 结构体。`EntryInput`、`BatchUpdateInput`、`ProjectInput` 均标 `#[serde(rename_all = "camelCase")]`；`EntryInput.is_favorite` 是必填字段（没有 `#[serde(default)]`）。
- `entries.rs`——条目读取、创建、更新、回收站、收藏与批量更新。写入前由 `encrypt_ops_fields` 及 `create_entry`/`update_entry` 完成各字段的 AAD 绑定加密；读取时按对应的 `entry_id|field` 解密；`batch_update_entries_in_pool` 支持批量增删标签、修改分类与 `project_id`；`get_entries`/`get_trash_entries` 受 `MAX_ENTRIES_FETCH` 上限约束。
- `entry_writes.rs`——条目写入的唯一落库路径 `insert_entry_row`：把调用方已加密好的 `NewEntryRow` 字段插入 `entries`，并写入 RFC3339 的 `created_at`/`updated_at` 时间戳；**它本身不做任何 AAD 加密**（加密在 `entries.rs`、CSV 导入与交接导入等调用方完成）。
- `projects.rs`——一级项目 CRUD：`get_projects`、`create_project`、`update_project`、`delete_project`。项目名用 `encryption::entry_aad(project_id, "name")`（AAD `project_id|name`）加密；`DEFAULT_PROJECT_ID = "default"` 是回填/新库的默认项目（`name` 为 `NULL`，UI 显示本地化的「默认项目」）；`delete_project` 在事务内软删除项目及其下全部活跃条目；`resolve_project_id` 要求显式目标项目存在（否则 `"Project not found"`），空值回退默认项目。
- `rekey.rs`——`reencrypt_vault` 负责主密码变更/密钥迁移时的全库重加密（包括 `projects.name`），配合 `atomic_change_master_password` 保证原子性；`needs_rekey_migration` 检查 `vaults.key_salt` 是否为现代 v3 自校准盐，`migrate_to_v2_keys` 对旧盐做一次性升级（命令名沿用 v2，现代盐实际为 v3 格式）。
- `encryption.rs`——两层加密：① SQLCipher 整库加密；② 字段级 ChaCha20-Poly1305，AEAD 的 AAD 为 `entry_id|field`（如 `entry_aad(id, "password")`），密文被搬到其他条目/字段会认证失败。密钥由 Argon2id 从主密码 + salt 派生；v3 salt 内联自校准参数 `v3:m=<KiB>,t=<iters>:<base64>`，兼容旧版无前缀 UUID salt 与 v2 salt。所有敏感字段（密码、备注、TOTP 密钥、tags、host/port/db_*、SSH 私钥等）落盘前加密。
- `errors.rs`——集中脱敏 SQLx/IO/加密错误，只向前端返回稳定错误码（如 `DatabaseError`），完整错误写 stderr。
- `handover.rs`——交接导出（离线加密 HTML / Markdown / CSV）与加密 HTML 导入：Markdown/CSV 明文导出需再次验证主密码（查 `master_hash` 调 `verify_password`，失败返回 `InvalidMasterPassword`），加密 HTML 要求至少 8 位临时口令；加密 HTML 导入沿用 CSV 导入的 5 元组去重键 `(title, username, url, host, password)`。
- `backup.rs`——手动 + 自动备份相关命令。恢复操作会直接覆盖现存数据库文件（先校验暂存副本再原子换入）；登录屏「从备份恢复」使用 `list_backups_for_recovery` / `restore_backup_for_recovery`（仅锁定态可用）。
- 命令注册：每个新增的 `#[tauri::command]` 都必须加进 `lib.rs` 里的 `tauri::generate_handler![...]` 列表（当前共 36 条），否则前端 `invoke` 会在运行时报 "command not found"。

### 前端（React 19 + TypeScript + Vite 7）

- `App.tsx`——根组件，挂载 `useAutoLock` / `useAutoBackup` / `useUpdater`；启动时调用 `is_initialized` 检查是否已有金库，据此显示首次设置（`<Login isSetup />`）、登录屏或仪表盘。
- `pages/Login.tsx`——根据 `isSetup`：首次启动调用 `register_user` 设置主密码（≥8 位），已有金库调用 `login`。登录成功后依次调用 `needs_rekey_migration`（检查 `vaults.key_salt` 是否为现代盐）与 `migrate_to_v2_keys`（旧盐一次性升级，命令名沿用 v2 但现代盐为 v3 自校准格式；升级失败不阻断登录）；同时提供「从备份恢复」流程：`list_backups_for_recovery` 列出应用备份，`restore_backup_for_recovery` 在锁定态恢复。成功后后端把派生密钥存入 `AppState`，前端把 `useAppStore.setAuthenticated(true)` 置位。
- `pages/Dashboard.tsx`——解锁后的主壳层，承载项目侧边栏、列表、详情、设置、新建流程，以及拖拽条目到项目 / 批量移动（`moveEntriesToProject` → `batch_update_entries`）。
- `store/index.ts`——单一 Zustand store，字段为 `isAuthenticated`、`language`、`autoLockDuration`、`clipboardClearDuration`、`autoBackupInterval`、`autoCheckUpdates`、`sortMode: 'alpha' | 'recent'`（**没有** `theme` / 视图模式字段）。用 `persist` 中间件（key `glyph-storage`）持久化，但 `partialize` 只保存语言与设置项，不持久化 `isAuthenticated`。**加密密钥永远不会出现在这里**——只有后端持有。
- `hooks/useAutoLock.ts`——自动锁定由**后端权威计时**：前端在真实输入事件时节流（5 秒）调用 `heartbeat`，并每 15 秒轮询 `check_auto_lock({ idleSecsThreshold })`；空闲超时由后端 `check_auto_lock` 清空 `AppState` 密钥并关闭 SQLCipher 连接池，前端收到 `true` 后只把 `setAuthenticated(false)` 置位。`logout` 仅用于用户显式退出（点击退出按钮）。
- `hooks/useAutoBackup.ts`——认证后立即调用一次 `create_backup`，随后按 store 的 `autoBackupInterval`（默认 30 分钟，`0` 关闭）定时调度；Settings 提供 Off/15min/30min/1h/6h/24h。
- `hooks/useCapsLock.ts`——大写锁定状态检测提示。
- `hooks/useUpdater.ts`——基于 `@tauri-apps/plugin-updater` + `plugin-process` 的更新检查、下载进度、安装与重启状态机。
- `components/TagInput.tsx`——自由标签输入（规范化、去重、回车/逗号分隔）。
- `components/CategorySelector.tsx`——二级固定分类选择器（5 类：`login` / `server` / `database` / `secure_note` / `other`）。
- `components/HandoverExport.tsx`——交接导出向导（筛选、格式、字段开关、口令确认）。
- `components/UpdateBanner.tsx`——应用内更新提示与进度展示。
- `lib/ops.ts`——运维资产分类（`login` / `server` / `database` / `secure_note` / `other`）、数据库引擎列表与默认端口、Shell/DSN 安全复制格式化。
- `lib/projects.ts`——项目 IPC 类型、`DEFAULT_PROJECT_ID`、`entryProjectId`（空 `project_id` 归入 `default`）与 `projectDisplayName`（默认项目显示本地化标签）。
- `lib/backup.ts` / `lib/clipboard.ts` / `lib/avatar.ts`——备份类型与格式化、剪贴板安全复制与自动清除、条目头像辅助工具。
- `lib/i18n.ts`——中/英文翻译，语言选项存在 Zustand store。

### 加密字段的数据流

1. 前端通过 `invoke("create_entry", { payload: { title, username, passwordClear, ..., isFavorite: false } })` 发送明文——`EntryInput` 标了 `#[serde(rename_all = "camelCase")]`，所以 `payload` 内的字段是 camelCase（`passwordClear`、`isFavorite`、`projectId` 等），且 `isFavorite` 是必填字段（没有 `#[serde(default)]`）；`update_entry` 同样是 `{ id, payload: EntryInput }`。
2. 后端用 `state.require_key()?` 取出密钥（已锁定返回 "Unauthorized"），并用 `DbState::get()` 拿到已解密的 SQLCipher 连接池（未登录返回 "Unauthorized"）。
3. 写入前由调用方（`entries.rs::encrypt_ops_fields`、`create_entry`、`update_entry`，以及 CSV 导入 `import_export.rs`、交接导入 `handover.rs`）对每个字段用 `encryption::maybe_encrypt(plaintext, &key, &encryption::entry_aad(id, field))`（或 `encrypt_required` / `encrypt_aad`）产出带 AAD 绑定的密文；随后 `create_entry` 与导入路径走 `entry_writes::insert_entry_row` 落库，`update_entry` 直接执行 `UPDATE`。`insert_entry_row` 本身只绑参数并写时间戳，不做加密。
4. 读取时后端用对应 `entry_id|field` 的 AAD 先解密再序列化回前端——所以 `get_entry` 返回的是明文，**绝不要把完整条目对象写进日志**。

### 项目与分类

- **一级项目**：`projects` 表定义顶层分组，每个条目恰好属于一个项目（`entries.project_id`，空值/旧数据落入默认项目 `"default"`）。项目名用 AAD `project_id|name` 加密落盘；默认项目的 `name` 为 `NULL`，界面显示本地化的「默认项目」。IPC 结构体为 `Project`（`id, name, created_at, updated_at`）与 `ProjectInput`（`name`，`#[serde(rename_all = "camelCase")]`）；命令为 `get_projects` / `create_project` / `update_project` / `delete_project`（删除项目会同时软删除其下全部活跃条目）。
- **二级固定分类**：条目 `category` 仍是固定的 5 类：`login`（登录信息）、`server`、`database`、`secure_note`、`other`；前端由 `lib/i18n.ts` 与 `components/CategorySelector.tsx` 定义。
- **拖拽/批量移动**：`Dashboard.tsx` 支持把条目拖拽到侧边栏项目上（`moveEntriesToProject`），以及选中多条后通过批量面板修改项目（`BatchUpdateInput.project_id`）；两者都调用 `batch_update_entries`。
- **迁移与 rekey**：`src-tauri/migrations/20261215000002_add_projects.sql` 新增 `projects` 表与 `entries.project_id` 列，为已有金库回填 `default` 项目并把空 `project_id` 的条目归入 `default`；`rekey.rs::reencrypt_vault` 会同时重加密 `projects.name`（AAD `project_id|name`）。

### 运维（Ops）资产能力

- **5 类固定二级分类**：`login`（登录信息）、`server`、`database`、`secure_note`、`other`。
- **自由标签**：`tags` 以 JSON 数组加密存储（`encode_tags` / `decode_tags` 兼容旧分号/逗号分隔明文）。
- **结构化字段**：`host`、`port`、`db_engine`、`db_name`、`encrypted_ssh_key`，全部在应用层加密落盘；前端 `lib/ops.ts` 负责 CLI/DSN 安全复制（Shell 元字符转义）。
- **批量更新**：`batch_update_entries` 支持按 ID 批量增删标签、修改分类（`category`）与移动项目（`project_id`）。
- **交接导出**：支持离线加密 HTML、Markdown、CSV；Markdown/CSV 为明文导出，必须再次输入主密码验证；加密 HTML 需设置至少 8 位临时口令，可通过导入流程还原。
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
await invoke("create_entry", {
    payload: {
        title,
        username,
        passwordClear: password,
        isFavorite: false,
    },
});
// update_entry 同理：
await invoke("update_entry", {
    id,
    payload: { title, passwordClear: password, isFavorite: false },
});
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
pub async fn get_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<VaultEntryDetail, String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    let row = sqlx::query("SELECT ... FROM entries WHERE id = ?")
        .bind(&id)
        .fetch_optional(&pool)
        .await
        .map_err(crate::errors::redact_db)?
        .ok_or("Entry not found")?;
    // 用 key 解密各字段后返回 VaultEntryDetail
}
```

**状态访问**——通过 `AppState` 的 helper，不要直接锁 mutex：

```rust
let key = state.require_key()?; // 返回 EncryptionKey 克隆；已锁定返回 "Unauthorized"
state.require_authenticated()?; // 只检查解锁状态（不拷贝密钥）
let pool = db.get()?;           // 连接池未打开返回 "Unauthorized"
```

**结构体定义**——IPC 结构体只派生 serde（不派生 `sqlx::FromRow`），查询结果用 `sqlx::Row::get` 手动取值；需要前端传 camelCase 的输入结构体标 `#[serde(rename_all = "camelCase")]`：

```rust
#[derive(serde::Serialize, serde::Deserialize)]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub project_id: Option<String>,
    pub is_favorite: bool,
    // ...
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryInput {
    pub title: String,
    pub password_clear: String,
    pub is_favorite: bool, // 必填，没有 serde(default)
    // ...
}
```

**模块组织**：

- 顶层 `mod` 声明放在 `lib.rs`（包括 `backup`、`commands`、`database`、`encryption`、`errors`、`handover`、`rekey`、`state` 等；`encryption_tests` 是 `#[cfg(test)] mod encryption_tests;`）
- 命令子模块（`auth`、`entries`、`entry_writes`、`projects`、`import_export`、`master_password`）在 `commands/mod.rs` 声明并 `pub use <mod>::*;` re-export
- 测试放在独立的 `*_tests.rs` 文件并加上 `#[cfg(test)]`（如 `encryption_tests.rs`），集成测试放 `src-tauri/tests/`
- 命令在 `lib.rs` 里通过 `tauri::generate_handler![]` 注册

**命名**：

- 函数、变量、模块用 `snake_case`
- 类型与结构体用 `PascalCase`
- 常量用 `SCREAMING_SNAKE_CASE`

## 数据库写法

**SQLx 查询**——使用裸 SQL 与 `?` 占位符；连接池从 `db.get()?` 获取（`DbState.pool` 是私有的），错误用 `crate::errors::redact_db` 脱敏：

```rust
let pool = db.get()?;
sqlx::query("SELECT id, title FROM entries WHERE deleted_at IS NULL")
    .fetch_all(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

sqlx::query("INSERT INTO entries (id, title) VALUES (?, ?)")
    .bind(&id)
    .bind(&title)
    .execute(&pool)
    .await
    .map_err(crate::errors::redact_db)?;
```

**迁移**——位于 `src-tauri/migrations/`，在注册/登录打开 SQLCipher 连接池时由 `sqlx::migrate!("./migrations")` 自动运行（不是应用启动时；`setup` 不打开连接池）。**只能追加**，命名为 `YYYYMMDDHHMMSS_name.sql`，不要修改已有迁移。`20261215000002_add_projects.sql` 新增 `projects` 表与 `entries.project_id` 列并回填 `default` 项目。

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
- **认证状态检查**：在敏感操作前调用 `state.require_key()?` / `state.require_authenticated()?`，并通过 `DbState::get()` 确认 SQLCipher 连接池已打开（未登录返回 "Unauthorized"）；不要直接 `.lock().unwrap()`（`state.rs` 提供 poison-safe 的 `lock_recover`）。
- **新增加密列必须同步所有读写与迁移路径**（踩过坑）：每次给 `entries` 表新增需要加密的列，**必须同步更新 `entries.rs` 的写入（`encrypt_ops_fields`/`create_entry`/`update_entry`）与读取解密路径、`commands/entry_writes.rs::insert_entry_row` 的列与 `NewEntryRow`、导入/交接写入路径，以及 `rekey.rs::reencrypt_vault`**，否则改主密码后旧密文无法解密、或新条目写入缺字段。别忘了 `commands/mod.rs` 的 `EntryInput`/`VaultEntry`/`VaultEntryDetail` 结构体。
- **AAD 必须一致**：字段级加密的 AAD 固定为 `entry_id|field`（`encryption::entry_aad`）。加密与解密、rekey 三处必须使用完全相同的 `field` 名（如 `ssh_key` 对应数据库列 `encrypted_ssh_key`），否则认证失败。
- **SQLCipher 整库加密**：不要绕过 `open_encrypted_pool` 自行 `SqlitePool::connect`；数据库文件在磁盘上整体加密，同时字段级加密仍然保留（纵深防御）。
- **更新签名**：`src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 必须与 `scripts/setup-updater-key.sh` 生成的公钥一致；私钥与口令只放 GitHub Secrets（`TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`），**绝不要提交到仓库**。
- **软删除**：使用 `deleted_at` 列，不要真删。
- **Tauri 命令命名**：Rust 端命令的**顶层参数名** `snake_case` 会映射到前端 `camelCase`（如 `idle_secs_threshold` ↔ `idleSecsThreshold`）。但 `create_entry` / `update_entry` 的顶层参数是 `payload`，字段在 struct 内：`EntryInput` 标了 `#[serde(rename_all = "camelCase")]`，所以必须传 `{ payload: { passwordClear, isFavorite, ... } }`。常见 bug 是漏掉 `payload` 包装（写成 `invoke("create_entry", { password_clear: ... })`）或在 `payload` 里继续写 snake_case（如 `password_clear` / `is_favorite`），结果 Rust 端报缺字段或拿到 `undefined`。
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
3. 若为加密字段：在调用方完成 AAD 加密/解密（`entries.rs` 的 `encrypt_ops_fields`/`create_entry`/`update_entry` 与读取路径、`import_export.rs`、`handover.rs`），并同步 `entry_writes.rs::insert_entry_row`（`NewEntryRow` 列）、`rekey.rs::reencrypt_vault` 与 `commands/mod.rs` 的 IPC 结构体
4. 更新前端 `store/index.ts` 里的类型及 `components/` 相关表单/展示
