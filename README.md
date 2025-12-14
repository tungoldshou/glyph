# RustVault 🔐

<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" height="128" alt="RustVault Icon">
</p>

<p align="center">
  <strong>一款安全、离线、跨平台的本地密码管理器</strong>
</p>

<p align="center">
  使用 Rust + Tauri v2 + React 构建，零网络依赖，数据完全本地存储。
</p>

---

## ✨ 功能特性

### 🔒 安全核心
- **强加密**: 使用 ChaCha20-Poly1305 对称加密算法保护所有敏感数据
- **Argon2 密钥派生**: 主密码通过 Argon2 算法安全哈希与派生
- **零网络依赖**: 所有数据完全存储在本地 SQLite 数据库中，无任何网络请求
- **自动锁定**: 支持自定义空闲时间后自动锁定应用
- **剪贴板自动清除**: 复制密码后 30 秒自动清除剪贴板
- **自动备份**: 每 30 分钟自动备份数据库，登录时也会自动备份，保留最近 5 个备份

### 📦 密码管理
- **完整 CRUD**: 创建、查看、编辑、删除密码条目
- **分类管理**: 支持登录、银行卡、WiFi、笔记、身份证等多种分类
- **收藏功能**: 快速访问常用条目
- **回收站**: 误删数据可恢复，支持永久删除
- **模糊搜索**: 使用 Fuse.js 实现智能模糊搜索
- **快捷复制**: 列表视图悬停显示快捷按钮，一键复制用户名、密码、2FA 验证码、URL

### 🔑 高级功能
- **TOTP 支持**: 内置 Google Authenticator 兼容的两步验证码生成器
- **密码生成器**: 可自定义长度、字符类型的强密码生成器
- **导入/导出**: 支持 CSV 格式的数据导入导出 (导出时自动解密)
- **修改主密码**: 支持修改主密码并自动重新加密所有数据
- **备份与恢复**: 手动或自动备份数据库，支持从任意备份恢复

### 🎨 用户体验
- **Apple 风格 UI**: 毛玻璃效果、流畅动画、深色/浅色主题
- **列表视图**: 紧凑的列表布局，直接显示备注内容
- **多语言支持**: 中文 / English
- **键盘快捷键**: Cmd/Ctrl+F 搜索, Cmd/Ctrl+N 新建, Esc 返回

---

## 🛠 技术栈

| 层级 | 技术 |
|------|------|
| **框架** | [Tauri v2](https://tauri.app/) |
| **后端** | Rust |
| **前端** | React + TypeScript + Vite |
| **样式** | Tailwind CSS v4 |
| **动画** | Framer Motion |
| **数据库** | SQLite (via SQLx) |
| **加密** | ChaCha20-Poly1305, Argon2 |
| **状态管理** | Zustand |

---

## 🚀 快速开始

### 环境要求

- [Node.js](https://nodejs.org/) >= 18
- [Rust](https://www.rust-lang.org/tools/install) >= 1.70
- [Tauri CLI](https://tauri.app/start/prerequisites/)

### 安装与运行

```bash
# 克隆仓库
git clone https://github.com/your-username/rust-vault.git
cd rust-vault

# 安装前端依赖
npm install

# 开发模式运行
npm run tauri dev

# 构建生产版本
npm run tauri build
```

---

## 📁 项目结构

```
rust-vault/
├── src/                    # React 前端源码
│   ├── components/         # UI 组件
│   ├── pages/              # 页面 (Login, Dashboard)
│   ├── store/              # Zustand 状态管理
│   └── lib/                # 工具函数, i18n
├── src-tauri/              # Rust 后端源码
│   ├── src/
│   │   ├── commands.rs     # Tauri 命令 (业务逻辑)
│   │   ├── encryption.rs   # 加密模块
│   │   └── database.rs     # 数据库初始化
│   └── migrations/         # SQLite 迁移脚本
└── ...
```

---

## 🔐 安全说明

1. **主密码** 是唯一的密钥，丢失后无法恢复数据。请务必牢记。
2. 所有密码、备注、TOTP 密钥均使用 **ChaCha20-Poly1305** 加密存储。
3. 数据库文件默认存储在操作系统的应用数据目录中。
4. 本应用不进行任何网络通信，可在完全离线环境下使用。

---

## 📄 许可证

[MIT License](LICENSE)

---

## 🙏 致谢

- [Tauri](https://tauri.app/) - 构建优秀桌面应用的框架
- [shadcn/ui](https://ui.shadcn.com/) - 优雅的 UI 组件
- [Lucide Icons](https://lucide.dev/) - 精美的图标库
