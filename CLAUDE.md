# CLAUDE.md

本文件为 Claude Code (claude.ai/code) 在此仓库中工作时提供指引。

## 项目概览

Glyph 是一个安全、离线、跨平台的本地密码管理器：

- **后端**：Rust + Tauri v2 + SQLx (SQLite)
- **前端**：React 19 + TypeScript + Vite 7
- **样式**：Tailwind CSS v4（PostCSS 模式，**没有** `tailwind.config.js`）
- **状态**：Zustand + persist 中间件
- **加密**：ChaCha20-Poly1305 + Argon2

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

前端没有配置独立的测试运行器——只有 Rust 端有单元测试（位于 `src-tauri/src/encryption_tests.rs`）。

## 目录结构

```
glyph/
├── src/                      # React 前端
│   ├── components/           # UI 组件（含 ui/ 基础组件）
│   ├── pages/                # Login, Dashboard
│   ├── store/                # Zustand 状态 (index.ts)
│   ├── hooks/                # 自定义 hooks (useAutoLock, useAutoBackup)
│   ├── lib/                  # 工具 (i18n.ts, password.ts, utils.ts)
│   └── layout/               # 布局组件
├── src-tauri/                # Rust 后端
│   ├── src/
│   │   ├── lib.rs            # Tauri 应用入口、命令注册
│   │   ├── commands.rs       # 主要 Tauri 命令（CRUD + 导入导出）
│   │   ├── encryption.rs     # ChaCha20 + Argon2 加密
│   │   ├── encryption_tests.rs # 加密单元测试
│   │   ├── database.rs       # SQLite 连接池初始化
│   │   ├── state.rs          # AppState（内存中的加密密钥）
│   │   └── backup.rs         # 备份/恢复命令
│   └── migrations/           # SQLx 迁移脚本
└── package.json
```

## 架构

React 前端 (`src/`) 与 Rust 后端 (`src-tauri/src/`) 之间的边界是 **Tauri IPC 通道**：所有数据访问都通过 `invoke("command_name", { args })` 完成。

### 后端（Rust / Tauri v2）

- `lib.rs`——Tauri 应用入口。先同步初始化 `AppState`（保存内存中的加密密钥），然后异步打开 SQLite 连接池并 `manage(DbState)`。这意味着 **启动瞬间数据库连接池并不可用**——早期命令必须容忍它尚未就绪，或在登录界面之后再调用。
- `state.rs`——`AppState { key: Mutex<Option<[u8; 32]>> }`。`key` 为 `None` 表示金库已锁定。任何访问加密数据的命令必须先把密钥从 mutex 里克隆出来，遇到 `None` 直接返回 "Unauthorized"。
- `commands.rs`——所有 CRUD 命令以及登录注册（`is_initialized`、`register_user`、`login`、`logout`）、导入导出、修改主密码、回收站/恢复、收藏功能。
- `encryption.rs`——对称加密使用 ChaCha20-Poly1305，用 Argon2 从主密码 + salt 派生 32 字节密钥。所有敏感字段（密码、备注、TOTP 密钥）都是落盘前加密。
- `database.rs`——在操作系统应用数据目录下打开 SQLite 连接池，并在启动时按编号顺序运行 `src-tauri/migrations/` 下的迁移脚本。
- `backup.rs`——手动 + 自动备份相关命令。恢复操作会直接覆盖现存数据库文件。
- 命令注册：每个新增的 `#[tauri::command]` 都必须加进 `lib.rs` 里的 `tauri::generate_handler![...]` 列表，否则前端 `invoke` 会在运行时报 "command not found"。

### 前端（React 19 + TypeScript + Vite 7）

- `pages/Login.tsx`——调用 `is_initialized`，然后视情况调用 `register_user`（首次启动）或 `login`。成功后后端把派生密钥存入 `AppState`，前端把 `useAppStore.setAuthenticated(true)` 置位。
- `pages/Dashboard.tsx`——解锁后的主壳层，承载列表、详情、设置、新建流程。
- `store/index.ts`——单一 Zustand store（认证状态、语言、主题、视图模式等），用 `persist` 中间件持久化。**加密密钥永远不会出现在这里**——只有后端持有。
- `hooks/useAutoLock.ts`——空闲计时器，到时调用 `logout` 清掉 `AppState` 中的密钥。
- `hooks/useAutoBackup.ts`——登录时与每 30 分钟自动调用 `create_backup`。
- `lib/i18n.ts`——中/英文翻译，语言选项存在 Zustand store。

### 加密字段的数据流

1. 前端通过 `invoke("create_entry", { passwordClear })` 发送明文——注意 camelCase 参数对应 Rust 端的 `password_clear`。
2. 后端从 `AppState.key`（Mutex）取出密钥——金库已锁定时直接返回错误。
3. `encryption::encrypt(plaintext, &key)` 产出一段加密 blob 存进数据库。
4. 读取时后端先解密再序列化回前端——所以 `get_entry` 返回的是明文，**绝不要把完整条目对象写进日志**。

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

**绝不存储明文**——所有敏感字段都走 `encrypt()` / `decrypt()`：

```rust
let encrypted_password = encryption::encrypt(&password_clear, &key)?;
let decrypted = encryption::decrypt(&encrypted_data, &key)?;
```

**密钥派生**——从主密码 + salt 派生：

```rust
let key = encryption::derive_key(&password, &key_salt);  // 返回 [u8; 32]
```

## 测试

Rust 单元测试（位于 `encryption_tests.rs`）：

```rust
#[test]
fn test_encrypt_decrypt() {
    let key = encryption::derive_key("password", "salt");
    let encrypted = encryption::encrypt("secret", &key).unwrap();
    let decrypted = encryption::decrypt(&encrypted, &key).unwrap();
    assert_eq!(decrypted, "secret");
}
```

运行：`cd src-tauri && cargo test`

## 容易踩的坑

- 前端有类似 `password.ts` 这样的工具用于 **生成** 密码，但是 **只有 Rust 端能接触加密密钥**。不要把加密逻辑挪到 JS 里。
- **剪贴板自动清除**：用户可在 Settings 选 10s/30s/60s/2min/Never；store 字段是 `clipboardClearDuration` (ms)，0 = Never。新增任何复制动作要读这个值并 `> 0` 才计时清空，不要硬编码秒数。
- **认证状态检查**：在敏感操作前要检查 `state.key.lock().unwrap().is_none()`。
- **软删除**：使用 `deleted_at` 列，不要真删。
- **Tauri 命令命名**：Rust 端 `snake_case` 会映射到前端 `camelCase`。常见 bug 是 JS 那边写 `invoke("create_entry", { password_clear: ... })`，结果 Rust 端拿到 `undefined`。
- **Tauri camelCase 转换不递归进 struct**（踩过两次了）：上一条的自动转换**只作用于命令的顶层参数名**。如果你把多个参数收敛成 `payload: SomeStruct`，前端继续传 camelCase 字段，那么 struct 里的字段名必须用 `#[serde(rename_all = "camelCase")]` 标注，否则 runtime 会报 `missing field 'foo_bar'`。`cargo check / test` 和 `tsc` 都抓不到，**只有实跑才暴露**——所以 IPC 契约一旦改，请实操一遍相关流程，别只看绿勾。参考 commit `6efa620`。
- **Tauri 异步**：使用 SQLx 时，命令必须是 `async`。
- **Tailwind v4**：本项目用的是 PostCSS 模式，**没有 `tailwind.config.js`**。token、主题、扫描路径都由 `postcss.config.js` 加上 `src/index.css` 里的 `@import "tailwindcss"` 决定。别去新建 config 文件，要扩展请用 CSS 的 `@theme` 块。
- **ACL 权限**：fs 与 dialog 插件受 `src-tauri/capabilities/*.json` 的 ACL 限制。新增文件系统相关命令时要把路径加进白名单，否则会报 ACL 错误（参考 commit `668ef40` 中备份导出的修复案例）。

## 新增功能流程

### 新增 Tauri 命令

1. 在 `commands.rs` 中加上带 `#[tauri::command]` 的函数
2. 在 `lib.rs` 的 `invoke_handler(tauri::generate_handler![...])` 中注册
3. 前端调用：`invoke("command_name", { args })`

### 新增 React 组件

1. 在 `src/components/` 中创建
2. 复用 `src/components/ui/` 里的基础 UI 组件
3. 沿用现有的状态、loading、错误处理模式

### 新增数据库字段

1. 在 `src-tauri/migrations/` 中新增迁移文件
2. 更新 `commands.rs` 中相关结构体
3. 更新前端 `store/index.ts` 里的类型
