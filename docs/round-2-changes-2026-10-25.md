# 第二轮改动说明（2026-10-25）

本轮处理上一轮 review 报出的两条中等优先级问题，外加为支撑它们而必须动的一处底层
辅助函数。低优先级项一开始一律未动（处置判断见文末）；后续提交 `06f1e42` 按你的指定
收掉了其中的 ④ / ⑥ / ⑦ 三条，见文末同名小节。

- 基线提交：`4130305`（已 push）
- 本轮状态：**已改完、已跑全部门禁、已提交并推送**
- 改动范围：9 个文件修改 + 7 个文件新增，合计 `+2493 / −108`
- 后续提交 `06f1e42`：收掉低优先级 ④ / ⑥ / ⑦，4 个文件（3 改 1 新），`+214 / −25`，见文末同名小节

| 文件                                                      | 改动                                                                                  |
| --------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `src-tauri/src/commands/import_export.rs`（改，+151/−46） | 去重键加宽 + 逐行拒绝明细 + 抽出可测核心                                              |
| `src-tauri/src/backup.rs`（改，+160/−22）                 | 两条恢复入口共用一条路径 + `restorable` 字段 + 带 WAL 的快照装填 + 备份删除连 sidecar |
| `src-tauri/src/database.rs`（改，+117/−19）               | 锁定态快照带 WAL + 快照集合回滚 + 活库权限 0600                                       |
| `src-tauri/src/state.rs`（改，+12）                       | 新增 `require_locked()`                                                               |
| `src-tauri/src/lib.rs`（改，+2）                          | 注册 2 条新命令（26 → 28）                                                            |
| `src/pages/Login.tsx`（改，+338/−2）                      | 登录页「从备份恢复」+ 登录/恢复互斥                                                   |
| `src/components/Settings.tsx`（改，+154/−19）             | 导入结果可展开的逐行明细                                                              |
| `src/lib/i18n.ts`（改，+76）                              | 新增 32 键 × en/zh，并修正两条文案                                                    |
| `src-tauri/tests/restore_rollback.rs`（改，+94）          | 新增「带 WAL 的快照恢复后不丢提交」回归测试                                           |
| `docs/round-2-changes-2026-10-25.md`（新）                | 本文档                                                                                |
| `scripts/verify-login.sh`（新）                           | 真实库登录校验（口令不回显、不落盘）                                                  |
| `src/lib/backup.ts`（新）                                 | Login / Settings 共用的备份类型与格式化                                               |
| `src-tauri/tests/csv_import.rs`（新，313 行）             | 6 个去重/拒绝明细测试                                                                 |
| `src-tauri/tests/locked_recovery.rs`（新，235 行）        | 3 个锁定态快照/回滚/守卫测试                                                          |
| `src-tauri/tests/login_check.rs`（新，246 行）            | 2 个真实库登录校验（`#[ignore]`，需 `scripts/verify-login.sh`）                       |
| `src-tauri/tests/vault_permissions.rs`（新，132 行）      | 4 个库文件权限测试                                                                    |

---

> **历史快照说明**：本文记录 2026-10-25 当轮（基线 `4130305`）的改动；后续代码已有演进，当前实现以仓库为准。

## 1. CSV 去重键从 `(title, username)` 加宽到 `(title, username, url, password)`（后续又加宽为 5 元组，含 `host`）

**改的是哪一段**：`src-tauri/src/commands/import_export.rs` 的 `import_csv_into`。
原来只建 `HashSet<(String, Option<String>)>`，导入前查 `SELECT id, title, username`；
现在查 `SELECT id, title, username, url, encrypted_password`，解密后建
`HashSet<(String, Option<String>, Option<String>, Option<String>)>`。

> **当前实现补注**：以上 4 元组是 2026-10-25 当时的实现；当前代码已把去重键进一步加宽为 5 元组 `(title, username, url, host, password)`（`EntryIdentity`，见 `import_export.rs`；`handover.rs` 也定义了相同的 5 元组 `EntryIdentity`）。

**前后行为差异**：

| 场景                           | 改前                       | 改后                           |
| ------------------------------ | -------------------------- | ------------------------------ |
| 同一份 CSV 导两次              | 第二次全部跳过             | 第二次全部跳过（**未回退**）   |
| 同标题同用户名、**不同站点**   | 第二条被当重复**静默丢弃** | 两条都导入                     |
| 同账号**换了密码**（轮换）     | 新密码那条被丢弃           | 两条都导入                     |
| 现有条目密码解不开（迁移残留） | 可能吞掉入站行             | 该条不参与去重，入站行照常导入 |

**为什么第二列和第三列的问题原来是真 bug**：`(title, username)` 在真实用户库里
碰撞率很高——「GitHub / octocat」在两个自建实例上、或同一个账号换了密码，都会被
判成重复。用户唯一的反馈是一个没有名字的计数。

**新增的一个行为**：已软删除（回收站）的条目仍参与去重（`SELECT` 不过滤
`deleted_at`）。这是**沿用了改前的语义**，本轮没动。含义是：删掉某条后再导同一份
CSV，那条不会被重新导入。判断：可接受，但若你觉得反直觉，改一行 `WHERE deleted_at
IS NULL` 即可反过来——这属于行为选择，不是 bug，所以没有擅自改。

**风险**：去重变宽松 → 同一份来源的 CSV 若本身含两条字段几乎相同的行，现在会都导入，
不再互相吞掉。这是有意的（宁可多一条让用户删，也不静默丢一条）。反方向的风险
（漏判重复导致库变脏）没有变化。

**回滚方式**：`git checkout 4130305 -- src-tauri/src/commands/import_export.rs`。
只影响导入路径，不迁移数据、不碰已有条目。

---

## 2. 跳过/重复的行现在能展开看到是哪几条

**改的是哪一段**：同一个文件。`ImportResult` 增加 `rejected: RejectedRow[]`：

```rust
pub struct RejectedRow {
    pub line: u32,      // 记录序号，表头算 1，即电子表格行号
    pub reason: String, // duplicate | malformed | missing-title | missing-password
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
}
```

**前后行为差异**：

|                   | 改前                                | 改后                                               |
| ----------------- | ----------------------------------- | -------------------------------------------------- |
| `import_csv` 返回 | `{ imported, skipped, duplicates }` | 再加 `rejected[]`                                  |
| 用户看到          | 一句「导入 80，跳过 20，重复 12」   | 同一句 + 可展开的逐行清单                          |
| 明细分页          | 无                                  | 最多 200 条，超出时 UI 说明被截断                  |
| 计数              | 精确                                | 精确（`skipped` / `duplicates` 不受 200 上限影响） |

**要注意的一个既有语义**：csv crate 默认 `flexible(false)`，即**列数必须与表头一致**。
所以一条 6 列的行在 7 列表头下会被解析器直接报错（`rejected` 里是 `malformed`，
且拿不到 title），而不是走「列数不足」那条分支。预览（`parse_preview`）用的是同一
套默认值，因此预览和导入对「哪些行有效」的判断一致。本轮**没有**改这个严格性——
放开会改变既有导入行为，与你「别让已有导入流程回退」的要求相反。测试里已经把这条
语义钉住了。

**风险**：`rejected` 是新增字段，旧前端读不到也不报错（TS 里标成可选）。200 条上限
是 IPC 与 DOM 的保护，不影响计数正确性。

**回滚方式**：同上，`git checkout 4130305 -- src-tauri/src/commands/import_export.rs`

- `git checkout 4130305 -- src/components/Settings.tsx src/lib/i18n.ts`。

---

## 3. 登录页可直接选备份恢复，且复用同一套校验与回滚

**做法**：没有另写一份恢复实现。新命令只是**状态守卫 + 调用同一个 `run_restore`**：

```
restore_backup          → require_authenticated() → run_restore()
restore_backup_for_recovery → require_locked()     → run_restore()
                              ↑ 同一个函数
run_restore → resolve_backup_path → restore_vault_from_backup
```

对应地 `list_backups` / `list_backups_for_recovery` 也只差一个状态守卫，共用
`list_backup_files()`。

**新增 `require_locked()`**（`src-tauri/src/state.rs`）是 `require_authenticated()` 的
反向守卫。这样两条命令各自只在一个状态下可用：登录态不能走恢复入口（否则会在
正在服务 UI 的 pool 底下把文件换掉），锁定态不能走普通入口。

**`BackupInfo` 新增 `restorable: bool`**：由 `validate_restored_file()` 逐文件判定。
`pre_sqlcipher` 那份明文快照永远是 `false`，UI 把它灰掉并给出对应说明，而不是让用户
点下去必然失败。

**前端**（`src/pages/Login.tsx`）：表单下方一个不抢眼的「从备份恢复」文字按钮 →
模态框，含加载中 / 空列表 / 列表加载失败（内联错误 + 重试 + toast）三种状态；每行
显示文件名、修改时间、大小、来源徽章；不可恢复的行禁用并解释；两步确认（第二次明确
写出「磁盘上的金库文件会被替换、需要快照自己的主密码」）；成功后只 toast + 清空密码框，
**绝不自动登录**，并说明现在用哪个密码解锁；失败时把原始错误内联显示并停留在登录页。

**前后行为差异**：

|                           | 改前                               | 改后                       |
| ------------------------- | ---------------------------------- | -------------------------- |
| 库文件打不开 / 忘了主密码 | 只能看到「密码错误」，**无路可走** | 登录页 → 从备份恢复        |
| 首次启动（无金库）        | 只能「创建金库」                   | 也可直接恢复一份备份       |
| 恢复的实现                | 只有 Settings 里那一条             | 两条入口共用同一条代码路径 |

**风险**：

1. 锁定态允许替换文件 = 本地任何能操作 UI 的人都能换库。判断：不构成提权——备份文件
   本来就在用户自己 `~/Library/Application Support/com.glyph.app/backups/` 下，能在
   应用里点就能在 Finder 里拷。而且恢复前必然先落一份 `glyph_pre_restore_<ts>.db`。
2. 恢复后必须用**被恢复那份快照自己的主密码**，UI 已明确提示，不会自动登录，避免
   用户以为还能用旧密码。
3. 恢复前会先把当前库快照成 `pre_restore`，选错备份可再恢复回来。

**回滚方式**：后端 `git checkout 4130305 -- src-tauri/src/backup.rs
src-tauri/src/state.rs src-tauri/src/lib.rs`；前端 `git checkout 4130305 --
src/pages/Login.tsx src/lib/i18n.ts`，并删掉 `src/lib/backup.ts`。

---

## 4. 为支撑上面两条而动的两处底层辅助（本轮唯一的「顺带」改动）

### 4.1 锁定态的快照要连 `-wal` 一起带走

`database::snapshot_to_file` 原来在「没有 pool」时直接拒绝（因为 `VACUUM INTO` 和
checkpoint 都需要连接）。但登录页恢复时金库必然是锁定的，没有连接——要么拒绝（功能
不成立），要么换个做法。

现在锁定态改成 `fs::copy` 主文件 **+ `copy_wal_sidecar`**。这不是可选优化：应用崩溃
后，最近的提交可能全在 `-wal` 里，主文件只有空 schema（实测过：主文件 4096 字节、
`-wal` 288 KB）。只拷主文件会得到一个「看着成功、丢了最近全部写入」的快照——对密码
管理器是最坏的失败形态。

`-shm` 故意不拷：它是可重建的共享内存索引。

### 4.2 回滚改成「快照集合」

新增 `database::restore_snapshot_set(from, to)`：先 `purge_sidecars(to)` 再拷主文件、
再拷 `-wal`（如果快照有的话），两者都 `chmod 0600`。`rollback_pre_restore` 改成调它。

**必须先 purge 活库的 sidecar**：否则一份属于「旧库」的 `-wal` 会被 SQLite 回放进
刚拷进来的文件，直接 `file is not a database`。

**风险**：`snapshot_to_file` 的签名没变，`Some(pool)` 分支的行为也没变（VACUUM INTO →
失败则 checkpoint → 仍失败则报错，绝不返回不一致的备份）。只有 `None` 分支从「报错」
变成「带 WAL 拷贝」。

**回滚方式**：`git checkout 4130305 -- src-tauri/src/database.rs`。

---

## 测试与门禁（本轮全部实跑，均为 exit 0）

### Rust

| 门禁                                        | 结果                                            |
| ------------------------------------------- | ----------------------------------------------- |
| `cargo fmt --all --check`                   | 0                                               |
| `cargo clippy --all-targets -- -D warnings` | 0                                               |
| `cargo test`                                | **45 passed / 0 failed / 1 ignored**（改前 36） |

新增 9 个测试：

`src-tauri/tests/csv_import.rs`（6）

- `reimporting_the_same_csv_imports_nothing` —— 钉住旧行为，防回退
- `same_title_and_username_on_a_different_site_is_not_a_duplicate`
- `a_rotated_password_on_the_same_account_is_not_a_duplicate`
- `every_rejected_row_is_reported_with_its_reason` —— 逐行 line + reason 断言
- `rejected_detail_is_capped_while_the_counts_stay_exact`
- `an_undecryptable_existing_row_does_not_absorb_new_imports`

`src-tauri/tests/locked_recovery.rs`（3）

- `locked_snapshot_carries_the_wal_so_no_recent_write_is_lost`
- `restore_snapshot_set_replaces_the_main_file_and_clears_stale_sidecars`
- `require_locked_is_the_inverse_of_require_authenticated`

**测试本身出过一次假阳性，已修**：第一版「锁定态快照」测试假设
`SqlitePool::close()` 之后 `-wal` 还在。单独跑绿，全量跑红——因为 SQLite 在最后一个
连接关闭时会 checkpoint 并删掉 WAL，所以「干净关闭」根本不是有 WAL 的场景。改成显式
模拟崩溃（pool 还开着时把主文件 + `-wal` 拷到另一个目录），并先断言「只拷主文件时条目
数为 0」来证明 WAL 确实是必要条件。

### 前端

| 门禁                              | 结果                                      |
| --------------------------------- | ----------------------------------------- |
| `npx tsc --noEmit`                | 0                                         |
| `npx eslint src --max-warnings 0` | 0                                         |
| `npm run format:check`            | 0                                         |
| `npm run build`                   | 0（js 530.98 kB / css 51.87 kB）          |
| i18n parity                       | en 213 / zh 213，无单侧键，无占位符不匹配 |

### IPC 契约

脚本比对 `lib.rs` 的 `generate_handler!` 与全部 `invoke(...)` 调用：
**28 个注册命令 ↔ 28 个前端调用，used-but-not-registered = 0，registered-but-unused
= 0，参数名（camelCase 转换后）全部匹配**。

### 合成金库演练

```
GLYPH_DRILL_DB=/tmp/glyph-fixture/glyph.db \
GLYPH_DRILL_PASSWORD='fixture-password-123' \
GLYPH_DRILL_REQUIRE=1 cargo test --test vault_drill -- --nocapture --test-threads=1
→ 3 passed / 0 failed / 22.68s
```

日志确认两条路径都走到：

- `[glyph::backup] restore rejected before touching the vault: Backup file is not a valid database`
- `[glyph::rekey] change failed, rolling back: CryptoError` / `[drill] rollback reported: CryptoError，已自动回滚到修改前状态`

（用 `GLYPH_DRILL_REQUIRE=1` 是为了防止「没配 env 就直接跳过」这种假通过。）

---

## 低优先级项处置判断（本轮未动，等你定顺序）

| #   | 项                                                                          | 判断                                                                                                                                                                                                | 建议                                                                                                                                                                               |
| --- | --------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| ③   | 活库 `glyph.db` 权限 0644                                                   | **本轮已做**（见文末「③ 活库权限」一节）。原判断：**真问题，但危害有限**：SQLCipher 整库加密，文件本身打不开；暴露的是「有个 60 KB 的加密库」这一元数据。同一目录下 `backups/` 已经是 0700 / 0600。 | **建议做**，改 `database::open_encrypted_pool` 创建后 `chmod 0600` + 启动时收紧一次，约 15 行 + 1 个测试。风险极低（与备份同一套 `restrict_file_perms`）。**这就是你在等的那条。** |
| ④   | `pre_restore` 快照名只到秒                                                  | 1 秒内连续恢复两次，第二次会覆盖第一次的快照。人手点两次恢复不可能挤进同一秒，但自动化/未来功能可能。                                                                                               | 改成 `%Y-%m-%d_%H-%M-%S%.3f` 毫秒。3 行。建议顺手做。                                                                                                                              |
| ⑤   | `pre_rekey` / `pre_sqlcipher` / `~/Documents/Glyph-Rekey-Backup-*` 永不清理 | **这是特性不是 bug**：这三类都是「出事了能救回来」的保险单，自动删除反而是数据风险。真正的隐患是它们会无限累积占空间。                                                                              | 保留不删，但在 Settings 里显示占用总量 + 提供「打开目录」让用户自己清。本轮不建议动。                                                                                              |
| ⑥   | `list_backups` 按文件名排序 vs 轮换按 mtime                                 | 全部由同一个函数生成、格式固定，实际等价；只有用户手动把文件拷进来才会不一致。                                                                                                                      | 统一成 mtime，1 行。低风险，可做可不做。                                                                                                                                           |
| ⑦   | `timestamp_format.rs` 注释说「编译期内嵌」实际运行时读                      | 纯注释与实现不符（实现是对的：运行时读真实迁移文件，这样不会和文件漂移）。                                                                                                                          | 改注释，1 行。建议做。                                                                                                                                                             |
| —   | 导入后库体积增长 / 无 VACUUM                                                | 未在 review 里，顺带提一句：长期删除条目后 SQLite 文件不会缩小，但 SQLCipher 库才 60 KB，无实际影响。                                                                                               | 不做。                                                                                                                                                                             |

---

## 本轮刻意没做的事

- 没有 `git commit`，工作区改动原样留着等你确认。
- 没有 push。
- 没有碰用户真实金库；所有破坏性验证都在 `/tmp` 下的副本与合成 fixture 上跑。
- 没有改旧迁移文件（append-only），没有新增迁移。

---

## 附：真实库登录校验工具（本段新增）

在你要「用真实库验证一次能否正常登录」之后加的，不属于上面两条中等项，单独记一笔。

| 文件                             | 作用                                                                                                                                                                                                                                                                                                                                                             |
| -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `src-tauri/tests/login_check.rs` | 在**金库副本**上走一遍 `commands::login` 的实际步骤：`open_encrypted_pool` → 用 `verify_password` 复核 `vaults.master_hash` → 确认 `key_salt` 是 v2/v3（否则登录会触发 rekey 迁移）→ 用派生的列密钥逐条解密 `title`/`password`/`notes`/`totp`/`username`/`url`/`category` → 读 `_sqlx_migrations` 确认无失败迁移。另有一条反向用例：把密码改一个字符必须开不了。 |
| `scripts/verify-login.sh`        | `read -s` 收密码（不回显、不落盘、不进命令行），导出给上面那个测试，跑完 `unset`。                                                                                                                                                                                                                                                                               |

**为什么是副本**：破坏性验证落在 `/tmp` 的拷贝上，真库只被读一次（`fs::copy` 源）。跑之前会先用 `fs::copy` 把 `-wal`/`-shm` 一起带走 —— 崩溃过没干净关闭的库，最近提交在 WAL 里，只读主文件会验到一个过时的快照。

**为什么 `#[ignore]`**：这两条必须在有真密码时才跑。用 `#[ignore]` + `GLYPH_CHECK_REQUIRE=1` 双保险，`cargo test` 里它们显示 `ignored` 而不是「没做事但通过」——一个假装绿的检查比没有检查更危险。

### 前后行为差异

- 之前：没有任何办法在不打开 GUI 的情况下回答「这个密码还能开库吗、数据还完整吗」。演练脚本（`drill-real-vault.sh`）验的是改密码/恢复备份，不是登录。
- 之后：`./scripts/verify-login.sh` 一条命令给出答案，且失败会明确指出卡在「SQLCipher 打不开」还是「hash 不匹配」还是「某条记录解不开」。

### 风险

- 极低。只读真库（`fs::copy` 源），写操作全在 `/tmp/glyph-login-check-<pid>/`。
- 唯一副作用：`cargo test` 会再编译一次 crate（已编译过就只是增量链接）。

### 回滚

```bash
rm -f src-tauri/tests/login_check.rs scripts/verify-login.sh
```

---

## ③ 活库权限收紧到 0600（本轮追加，你点头后做的）

### 改了什么

| 位置                                              | 改动                                                                                                                                                                                                                                 |
| ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `src-tauri/src/database.rs`                       | 新增 `pub fn tighten_vault_file_perms(db_path: &Path)`：把 `glyph.db`、`glyph.db-wal`、`glyph.db-shm` 逐个 `chmod 0600`；文件不存在直接返回、不创建任何东西；失败只 `eprintln`，**返回 `()`，签名上就没法变成启动/登录的失败路径**。 |
| `src-tauri/src/database.rs` `ensure_data_dir`     | 在 `tighten_backups_dir` 之后调一次 —— 覆盖「旧版本写的 0644 库」，不需要用户先登录。                                                                                                                                                |
| `src-tauri/src/database.rs` `open_encrypted_pool` | 迁移跑完之后调一次 —— 覆盖「刚由 `register_user` 创建、文件此刻才出现」的库。                                                                                                                                                        |
| `src-tauri/tests/vault_permissions.rs`            | 新增 4 个测试（见下）。                                                                                                                                                                                                              |

### 前后行为差异

- 之前：`~/Library/Application Support/com.glyph.app/glyph.db` 是 `-rw-r--r--`（0644，进程 umask 决定）。同目录 `backups/` 已经是 0700/0600，只有主库不一致。
- 之后：主库与 sidecar 都是 `-rw-------`（0600），启动时无条件收敛一次，之后每次建库/开库再收敛一次。
- **`-wal` 和 `-shm` 也一起收紧**。`-wal` 里是尚未合并进主文件的提交，权限上不该比主库宽。

### 风险

- **极低**。SQLCipher 整库加密，0644 从来没让人读到内容；这条改的是「不对外宣告库的位置和大小」，以及消除同目录内唯一的不一致。
- 收紧后如果用户把库放在共享目录里协作使用，别人会读不到 —— 但这是单机离线密码管理器，不存在这个用法，且用户数据目录本来就是 0700。
- 唯一可能的失败模式是文件系统不支持 `chmod`（只读挂载、网络盘）。已按「失败只记日志」处理，不会阻断登录或启动。

### 回滚

```bash
git checkout 4130305 -- src-tauri/src/database.rs
rm -f src-tauri/tests/vault_permissions.rs
```

（`ensure_data_dir` 和 `open_encrypted_pool` 的两处调用都在 `database.rs` 里，一并回滚。）

### 测试，以及「这些测试真的会红吗」

`src-tauri/tests/vault_permissions.rs` 4 个用例：

| 测试                                                       | 断言                                               |
| ---------------------------------------------------------- | -------------------------------------------------- |
| `a_newly_created_vault_is_owner_only`                      | 新建库开出来就是 0600                              |
| `the_startup_sweep_tightens_a_legacy_world_readable_vault` | 手工把库改成 0644，跑 sweep 后变 0600              |
| `wal_sidecars_are_tightened_too`                           | 手工造一个 0644 的 `-wal`，跑 sweep 后变 0600      |
| `the_sweep_is_a_no_op_for_a_missing_vault`                 | 传给不存在的路径不报错、不创建文件、不留下任何东西 |

**变异验证**：把 `open_encrypted_pool` 里那处调用删掉，`a_newly_created_vault_is_owner_only` 立刻 FAILED，报 `left: 420 right: 384`（0o644 vs 0o600）。恢复调用后 4 passed。

---

## ④ 独立 diff 审查抓到的阻断项：恢复带 WAL 的快照会静默丢提交（本轮修，最重要的一条）

这条不在你布置的任务里 —— 是本轮改动的**副作用**被独立审查抓出来的，必须先修才能提交。

### 为什么是本轮造成的

本轮之前，「带 WAL 的备份文件」根本不存在：所有备份走 `VACUUM INTO`，产出的永远是单个文件。

本轮为了支持「金库锁定时也能造快照」（登录页恢复要用），在 `src-tauri/src/database.rs`
的 `snapshot_to_file(None, …)` 分支里改成「拷主文件 + 拷 `-wal`」。

于是快照第一次变成了**一对文件**。而 `stage_verified_backup` 仍然只拷主文件、
`restore_vault_from_backup` 又先 purge 活库的 sidecar —— 恢复一份带 WAL 的快照时，
主文件装上去、WAL 被丢掉，**报成功，但库里少了 WAL 里的全部提交**。

最难受的是：这份会被丢数据的快照，正是 `pre_restore` —— 用户用来撤销一次错误恢复的那份。

### 改了什么

| 位置                                                  | 改动                                                                                                                                 |
| ----------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `src-tauri/src/backup.rs` `stage_verified_backup`     | 若源文件有 `-wal`，一并拷到暂存副本旁边（`glyph.db.restore.tmp-wal`）并 chmod；任一步失败两个暂存文件都删掉                          |
| `src-tauri/src/backup.rs` `install_staged`（新）      | 先 `rename` 主文件，再 `rename` WAL —— **两次 rename 共用一个失败通道**，因为「主文件落地了但 WAL 没落地」必须走回滚，不能算部分成功 |
| `src-tauri/src/backup.rs` `restore_vault_from_backup` | 改用 `install_staged`；失败分支补删暂存 WAL；**删掉成功路径末尾的 `purge_sidecars`**（它会把刚装上的 WAL 删掉）                      |
| `src-tauri/src/backup.rs` `remove_backup_file`（新）  | 删备份时连 `-wal`/`-shm` 一起删；`cleanup_old` 的轮换和 `delete_backup` 都改用它                                                     |

单独那两条删除路径也必须改：轮换掉一个「主+WAL 成对」的快照时只删主文件，会留一个永远没人清的孤儿 WAL；
而且快照被半删之后既不能恢复也占了空间。

### 前后行为差异

- 之前（本轮改动之后、修复之前）：恢复带 WAL 的快照 → 主文件装上、WAL 丢弃 → 恢复「成功」但库里少了最新提交。实测就是这么演的：0 条。
- 之后：主文件与 WAL 一起装上 → 恢复后条目数与快照一致。
- 删除/轮换备份：之前只删主文件，可能留孤儿 `-wal`；之后成对删除。

### 风险

- **改动本身低风险**，但它是这一轮里唯一一处「往磁盘上多写一个文件」的路径，所以值得单列。
- 新增的一次 `rename` 引入了新的失败点：主文件已落地但 WAL rename 失败。这时会走原有的 `pre_restore` 回滚，把活库整个换回去 —— 也就是回到「恢复前」。**不会留下半装状态**。
- 如果备份文件的 `-wal` 存在但本身就是坏的，`validate_restored_file` 只看主文件头，拦不住；但真正打开失败会在下次登录时暴露，且 `pre_restore` 快照仍在。

### 回滚

```bash
git checkout 4130305 -- src-tauri/src/backup.rs
git checkout 4130305 -- src-tauri/tests/restore_rollback.rs
```

（回滚这两处等于连同本轮 `restorable` / 双入口也一起回退，所以实际上应当整体回滚本轮，见文末。）

### 测试，以及「这些测试真的会红吗」

新增 `src-tauri/tests/restore_rollback.rs::restoring_a_snapshot_with_a_wal_keeps_the_commits_in_it`：

1. 建库 → `seed_vault` 结束时 `pool.close()` 会把 WAL checkpoint 掉，所以**重新 `open_encrypted_pool` 并保持 pool 存活**；
2. 再插一条 `wal-only-entry` —— 这一条之后只存在于 `-wal` 里；
3. `snapshot_to_file(None, …)` 造一份锁定态快照，断言 `-wal` 确实存在（否则这条测试什么也没证明）；
4. 用另一个库做目标，跑真实的 `restore_vault_from_backup`；
5. 断言会话被锁定，且条目数 == `SEEDED_ENTRIES + 1`。

**变异验证（做了两次，第一次是失败的验证）**：

- 第一次把 `install_staged` 改回「只 rename 主文件」→ **测试仍然绿**。根因：`seed_vault` 干净关闭后 WAL 里没有任何提交，主文件本来就完整，装不装 WAL 没差别。**这个测试当时是无效的。**
- 补上 `wal-only-entry` 再变异 → FAILED，报 `left: 0 right: 4`。也就是：只装主文件时，库里**一条记录都没有**，而恢复流程一路报成功。

### 一并修掉的审查非阻断项

| 编号 | 内容                                                                               | 处置                                                          |
| ---- | ---------------------------------------------------------------------------------- | ------------------------------------------------------------- |
| B2   | i18n「重复」文案仍写「标题和用户名」                                               | 已改 en/zh 为「标题、用户名、网址和密码都相同」               |
| B3   | `restore_done_note` 声称一定留了快照，但从 setup 屏恢复时 `db_path` 不存在、不会留 | 已把文案改成「若原本已有保险库……」                            |
| B4   | 恢复进行中仍可点登录（`canSubmit` 不感知恢复状态）                                 | `canSubmit` 加 `!showRestore && !restoring`，让恢复与登录互斥 |
| B5   | `RejectedRow.line` 注释说等于表格行号                                              | 注释改为「CSV 记录号，非逐字节物理行号」，行为未动            |
| B10  | 本文档的数字漂移（写 `+884/−96`、3 个新文件）                                      | 已改为实测值 `+2493/−108`、9 改 7 增                          |

**本轮没修的非阻断项**（判断见下一节）：B1（去重集合里明文密码未 zeroize）、B6（rekey 回滚不装 WAL）、
B7（`restore_snapshot_set` 直接 `fs::copy` 不暂存）、B8（`locked_recovery.rs` 一条测试名与场景不符）、
B9（`verify-login.sh` 口令走环境变量）。

对 B1 的判断：明文口令本来就已经在这次导入的进程内存里（它来自用户选的 CSV），
把它多留在一个 `HashSet` 里到导入结束，没有新增暴露面；要修就得引入哈希比较，属于纯卫生改动，
本轮不做，留作可选。
B9 的判断：同一 UID 下 `ps -Ewww` 本来就能读到任何进程的环境变量，而能跑 `ps` 的人已经能
直接读 `~/Library/Application Support/com.glyph.app/`。这是「比现状更好」而非「补上漏洞」，留作可选。

---

## ⑤ 数据目录本身也收紧到 0700（本轮追加，你要求）

### 为什么还差这一处

③ 之后，`glyph.db` 与 `-wal`/`-shm` 是 0600，`backups/` 是 0700 —— 里面的东西都锁住了。
但再外面一层，`~/Library/Application Support/com.glyph.app/` 本身还是 `drwxr-xr-x`（0755），
是同机其他用户唯一还能看见的一件事：**这里有一个金库目录，里面有这些文件名，最后动过是几点**。

内容读不到，暴露的是元数据。既然 ③ 的目的就是「不对外宣告库在哪」，这一层不该留。

### 改了什么

| 位置                                              | 改动                                                                                                                                                                                                                                             |
| ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `src-tauri/src/database.rs`                       | 新增 `pub fn tighten_vault_dir_perms(db_path: &Path)`：取 `db_path.parent()`，`is_dir()` 不成立直接返回（**不创建**），否则 `restrict_dir_perms()` 设 0700；失败只 `eprintln`。返回 `()`，签名上就不可能成为启动/登录的失败路径 —— 与 ③ 同一套路 |
| `src-tauri/src/database.rs` `ensure_data_dir`     | 在 `tighten_vault_file_perms` 之后调一次（覆盖旧版本留下的 0755）                                                                                                                                                                                |
| `src-tauri/src/database.rs` `open_encrypted_pool` | 迁移跑完后调一次（覆盖 `register_user` 首次创建目录的时机）                                                                                                                                                                                      |
| `src-tauri/tests/vault_permissions.rs`            | +3 个测试（见下）                                                                                                                                                                                                                                |

### 前后行为差异

- 之前：`~/Library/Application Support/com.glyph.app/` 是 0755，同机其他用户可以列出目录、看到 `glyph.db` / `backups/` 的存在与大小与修改时间（但读不到内容）。
- 之后：0700，同机其他用户连目录都进不去。`backups/` 与 `glyph.db` 的既有权限不变。

### 风险

- **比 ③ 更低**。不涉及任何文件内容，也不涉及我们的写入路径 —— 只是目录的 mode 位。
- 唯一能想到的实际影响：如果有别的工具以**其他用户身份**读这个目录（例如以 root 跑的系统备份、或同一台机器上另一个账号的同步客户端），会被拒。但这台机器是单机离线密码管理器，数据目录本来就该是私有的。
- 不会影响 owner 自己的任何操作，包括应用内的「打开备份目录」（`open` 以同一用户身份跑）。
- 失败模式与 ③ 相同（只读挂载、网络盘不支持 chmod）：按「失败只记日志」处理，不阻断启动或登录。

### 回滚

```bash
git checkout 98c99df -- src-tauri/src/database.rs
```

（三处改动都在 `database.rs` 里；测试文件里新增的 3 个用例可用 `git checkout 98c99df -- src-tauri/tests/vault_permissions.rs` 一并回退。）
手动恢复现场：`chmod 0755 "$HOME/Library/Application Support/com.glyph.app"`。

### 测试，以及「这些测试真的会红吗」

`src-tauri/tests/vault_permissions.rs` 新增 3 个用例：

| 测试                                                           | 断言                                                      |
| -------------------------------------------------------------- | --------------------------------------------------------- |
| `a_newly_created_vault_directory_is_owner_only`                | 新建库后目录是 0700                                       |
| `the_startup_sweep_tightens_a_legacy_world_readable_directory` | 手工把目录改成 0755，跑 sweep 后变 0700                   |
| `the_directory_sweep_is_a_no_op_for_a_missing_path`            | 传给不存在的路径不报错、不创建目录、不改动上级目录的 mode |

**变异验证**：把 `ensure_data_dir` 与 `open_encrypted_pool` 里两处 `tighten_vault_dir_perms` 调用都删掉，
`a_newly_created_vault_directory_is_owner_only` 立刻 FAILED，报 `left: 493 right: 448`（0o755 vs 0o700）。恢复调用后 7 passed。

---

## 低优先级项 ④ / ⑥ / ⑦（后续提交 `06f1e42`，你指定一起收掉）

编号沿用上方「低优先级项处置判断」表（③–⑦）。注意与文末 `③` / `④` / `⑤` 三节的
自编号**不是同一套** —— 那三节按「本轮追加事项」顺序编，这里的 ④⑥⑦ 指原表里的条目。

三条各自「先用例、先确认红、再改实现」，⑦ 例外（纯注释，没有可红的用例）。

### ④ `pre_restore` 快照名从秒改到毫秒

**为什么**：同一秒内两次恢复会算出同一个快照名，第二次把第一次的快照写掉。而那份快照正是
「上一次恢复选错了，用它撤回来」的安全网 —— 下一次恢复顺手把它毁了。原判断里我写「人手点两次
恢复挤不进同一秒」，写用例时才发现这个说法站不住：恢复本身很快，慢的是解锁时的 Argon2；只要
第二次恢复落在已解锁的会话里（或走锁定路径），两次进同一秒完全正常。

**改了什么**

| 位置                     | 改动                                                                                     |
| ------------------------ | ---------------------------------------------------------------------------------------- |
| `src-tauri/src/backup.rs` | `restore_vault_from_backup` 里 `%Y-%m-%d_%H-%M-%S` → `%Y-%m-%d_%H-%M-%S-%3f`，并写明理由 |

固定宽度，字典序仍然等于时间序，`is_recognized_backup` / `backup_kind` / `cleanup_old` 都只看
前缀，不需要跟着改。**只动了 `pre_restore` 一处**；`glyph_backup_*`（轮换本来就按 mtime 处理）、
`glyph_pre_rekey_*`、`glyph_pre_sqlcipher_*` 保持秒级 —— 你已明确说另外三处不动。

**前后行为差异**

- 之前：`glyph_pre_restore_2026-10-25_04-07-05.db`，同秒两次恢复只剩一份。
- 之后：`glyph_pre_restore_2026-10-25_04-07-05-123.db`，同秒两次恢复留两份。

**风险**：无实质风险。文件名长 4 个字符；已存在的旧快照名不受影响（列表与恢复都不解析 stamp）。

**回滚**

```bash
git checkout 06f1e42^ -- src-tauri/src/backup.rs
```

只回滚这一行时注意别把 ⑥ 的改动一起带走（同一文件）；若要只回 ④，改回格式串即可。

**测试，以及「它真的会红吗」**

`src-tauri/tests/restore_rollback.rs::two_restores_in_the_same_second_keep_both_snapshots`：
先 `unlocked()` 一次，`wait_for_fresh_second()` 对齐到整秒开头，然后**同一对 `db`/`state` 连调两次**
`restore_vault_from_backup`（第一次走有 pool 的路径，第二次走锁定路径），断言 `pre_restore` 快照
有 2 份、且 stamp 长度为 23。

- 红：`got ["glyph_pre_restore_2026-10-25_04-07-05.db"]`，`left: 1 right: 2`。
- 绿：`cargo test --test restore_rollback` → 5 passed。

**这一版用例改过两次才对**，记在这里免得后人重踩：

1. 第一版把 `unlocked()` 放在循环里 —— 它要跑一次 Argon2（约 0.6 s），两次恢复被推到不同秒，
   **bug 存在时测试照样绿**。
2. 第二版解锁一次但没对齐秒边界，理论上有跨秒的运气成分；补 `wait_for_fresh_second()` 后确定。

### ⑥ 备份列表排序口径与轮换统一

**为什么**：`list_backups` 按文件名排序，`cleanup_old` 轮换按 mtime 排序。文件名里的时间戳只在
「文件从未被复制/移动过」时才等于 mtime；一旦备份被拷进这个目录、或被恢复流程写出，名字说的是
备份**被生成**的时刻，mtime 说的是它**落到这里**的时刻。两个顺序分叉后，用户看到的列表和它背后
的轮换规则对不上 —— 被轮换掉的可能不是列表最下面那条。

**改了什么**

| 位置                                        | 改动                                                                                        |
| ------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `src-tauri/src/backup.rs`                   | 排序改为 mtime 降序；mtime 相同时用文件名作稳定 tiebreak，不依赖 `read_dir` 的返回顺序        |
| `src-tauri/src/backup.rs`                   | 把 `read_dir` 循环抽成 `pub fn collect_backup_infos(dir: &Path) -> Vec<BackupInfo>`          |
| `src-tauri/src/backup.rs` `list_backup_files` | 变成 `get_backups_dir(...)? + collect_backup_infos(...)`，行为不变                          |
| `src-tauri/tests/backup_listing.rs`（新）    | 2 个用例                                                                                     |

**关于那次抽取**：`list_backup_files` 是私有函数且签名要 `tauri::AppHandle`，集成测试造不出来
（`tauri::test::mock_builder` 要开 tauri 的 `test` feature，等于新增 feature）。把循环抄进测试里
又会让「线上排序」和「被测排序」各自漂移。所以抽成 pub 函数供测试直调 —— 与前面为 CSV 抽的
`import_csv_into`、为恢复抽的 `restore_vault_from_backup` 是同一套做法。**纯抽取、行为不变、
无新依赖、无 IPC 形状变化**，你已确认这个抽取保持现状。

**前后行为差异**

- 之前：目录里 `glyph_backup_2026-12-31_…` 比 `glyph_backup_2026-01-01_…` 新，但后者排前面。
- 之后：新的在前，与 `cleanup_old` 的轮换顺序一致；mtime 相同时按文件名倒序，结果稳定。

**风险**：UI 里列表顺序会变（对用户是修正，但对「肌肉记忆点第几行」的人是变化）。无数据风险 ——
只是排序，不删不改任何文件。

**回滚**

```bash
git checkout 06f1e42^ -- src-tauri/src/backup.rs src-tauri/tests/backup_listing.rs
```

注意同上：`backup.rs` 里同时含 ④ 的改动。

**测试，以及「它真的会红吗」**

`src-tauri/tests/backup_listing.rs`：

| 测试                                        | 断言                                                                 |
| ------------------------------------------- | -------------------------------------------------------------------- |
| `backups_are_listed_newest_first_by_mtime`  | 名字更大但 mtime 更老的文件排在后面（先写它、`sleep(1100ms)`、再写新的） |
| `only_recognised_backup_files_are_listed`   | 只列正经备份；`glyph_pre_restore_*`、`-wal` sidecar、`unrelated.txt`、同名目录都跳过 |

- 红：`left: ["glyph_backup_2026-12-31_23-59-59.db", "glyph_backup_2026-01-01_00-00-00.db"]`。
- 绿：`cargo test --test backup_listing` → 2 passed。

`sleep(1100ms)` 是为了兼容只有秒级 mtime 粒度的文件系统（APFS 是纳秒，但测试要在任何盘上都稳）。

### ⑦ 迁移测试的注释与实现不符

**为什么**：`tests/timestamp_format.rs` 的 `apply_migration` 注释说迁移文件「embedded into the test
binary at compile time」，实际是运行时 `fs::read_to_string` 读 `env!("CARGO_MANIFEST_DIR")/migrations/<file>`。
实现是对的（这样改迁移不用重新编译测试，也不会和文件漂移），错的是注释。

**改了什么**：只改注释。`git diff` 里该文件过滤掉 `---`/`+++` 后只剩 `///` 行，没有代码、没有空白改动；
`cargo fmt --all --check` 退出 0，没有被格式化带着跑。

**前后行为差异**：无，纯文档。

**风险**：无。

**回滚**

```bash
git checkout 06f1e42^ -- src-tauri/tests/timestamp_format.rs
```

**测试**：没有可红的用例（无行为变更）。回归保障是 `cargo test --test timestamp_format` 仍 5 passed。

### 本轮刻意没做的事

- 没有把另外三处快照名（`glyph_backup_*` / `pre_rekey` / `pre_sqlcipher`）也对齐到毫秒 —— 你说不动。
- 没有改 `timestamp_format.rs` 里 `apply_migration` 的任何行为，只改注释。
- 没有新增依赖、没有新增 tauri feature、没有改 IPC 命令面（当时仍是 28 条；当前以 `src-tauri/src/lib.rs` 的 `tauri::generate_handler![]` 为准，已注册 36 条）。
- 没有碰用户真实金库；破坏性验证全在 `/tmp` 副本与合成 fixture 上。
- 没有动旧迁移文件（append-only），没有新增迁移。
