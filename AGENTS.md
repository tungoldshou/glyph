# AGENTS.md - RustVault Development Guide

> Guidelines for AI coding agents working in this Tauri v2 password manager codebase.

## Project Overview

RustVault is a secure, offline password manager built with:
- **Backend**: Rust + Tauri v2 + SQLx (SQLite)
- **Frontend**: React 19 + TypeScript + Vite 7
- **Styling**: Tailwind CSS v4 (PostCSS-based, no tailwind.config.js)
- **State**: Zustand with persistence
- **Encryption**: ChaCha20-Poly1305 + Argon2

## Build Commands

```bash
# Install dependencies
npm install

# Development (frontend + Tauri backend)
npm run tauri dev

# Build production
npm run tauri build

# Frontend only (Vite dev server)
npm run dev

# Type check
npx tsc --noEmit
```

## Rust Commands

```bash
# Run all Rust tests
cd src-tauri && cargo test

# Run a single test
cd src-tauri && cargo test test_encrypt_decrypt

# Run tests matching pattern
cd src-tauri && cargo test encryption

# Check compilation without building
cd src-tauri && cargo check

# Format code
cd src-tauri && cargo fmt

# Lint
cd src-tauri && cargo clippy
```

## Project Structure

```
rust-vault/
├── src/                      # React frontend
│   ├── components/           # UI components
│   ├── pages/                # Login, Dashboard
│   ├── store/                # Zustand state (index.ts)
│   ├── hooks/                # Custom hooks (useAutoLock, useAutoBackup)
│   ├── lib/                  # Utils (i18n.ts, password.ts, utils.ts)
│   └── layout/               # Layout components
├── src-tauri/                # Rust backend
│   ├── src/
│   │   ├── lib.rs            # Tauri app setup, command registration
│   │   ├── commands.rs       # Main Tauri commands (CRUD operations)
│   │   ├── commands_export.rs # Import/export commands
│   │   ├── encryption.rs     # ChaCha20 + Argon2 crypto
│   │   ├── encryption_tests.rs # Unit tests for encryption
│   │   ├── database.rs       # SQLite pool initialization
│   │   ├── state.rs          # AppState with encryption key
│   │   └── backup.rs         # Backup/restore commands
│   └── migrations/           # SQLx migrations
└── package.json
```

## Code Style Guidelines

### TypeScript/React

**Imports** - Order by:
1. React/hooks (`import { useEffect, useState } from "react"`)
2. Tauri APIs (`import { invoke } from "@tauri-apps/api/core"`)
3. UI components (`import { Button } from "@/components/ui/button"`)
4. Icons (`import { Loader2, Copy } from "lucide-react"`)
5. Libraries (`import { motion } from "framer-motion"`)
6. Local modules (`import { useAppStore } from "../store"`)
7. Types last

**Path Aliases** - Use `@/` for src-relative imports:
```typescript
import { cn } from "@/lib/utils"
import { Button } from "@/components/ui/button"
```

**Component Patterns**:
```typescript
// Functional components with explicit props interface
interface EntryDetailProps {
    id: string;
    onBack: () => void;
}

export default function EntryDetail({ id, onBack }: EntryDetailProps) {
    const [loading, setLoading] = useState(true);
    // ...
}
```

**State Management** - Zustand store in `src/store/index.ts`:
```typescript
const language = useAppStore((state) => state.language);
const setAuthenticated = useAppStore((state) => state.setAuthenticated);
```

**Tauri Command Calls**:
```typescript
const result = await invoke<boolean>("is_initialized");
await invoke("create_entry", { title, username, passwordClear: password });
```

**Styling** - Tailwind classes with `cn()` utility:
```typescript
import { cn } from "@/lib/utils";
<div className={cn("base-classes", condition && "conditional-class")} />
```

### Rust

**Error Handling** - Return `Result<T, String>` for Tauri commands:
```rust
#[tauri::command]
pub async fn get_entry(id: String, db: State<'_, DbState>) -> Result<VaultEntry, String> {
    sqlx::query(...)
        .fetch_one(&db.pool)
        .await
        .map_err(|e| e.to_string())?
}
```

**State Access** - Clone keys out of mutex immediately:
```rust
let key = {
    let guard = state.key.lock().unwrap();
    guard.clone().ok_or("Unauthorized")?
};
```

**Struct Definitions** - Derive serde + sqlx traits:
```rust
#[derive(serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    // ...
}
```

**Module Organization**:
- `mod` declarations in `lib.rs`
- Tests in separate `*_tests.rs` files with `#[cfg(test)]`
- Commands registered in `lib.rs` via `tauri::generate_handler![]`

**Naming**:
- `snake_case` for functions, variables, modules
- `PascalCase` for types and structs
- `SCREAMING_SNAKE_CASE` for constants

## Database Patterns

**SQLx Queries** - Use raw SQL with `?` placeholders:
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

**Migrations** - Located in `src-tauri/migrations/`, run automatically on startup.

## Encryption Patterns

**Never store plaintext** - All sensitive fields use `encrypt()`/`decrypt()`:
```rust
let encrypted_password = encryption::encrypt(&password_clear, &key)?;
let decrypted = encryption::decrypt(&encrypted_data, &key)?;
```

**Key derivation** - From master password + salt:
```rust
let key = encryption::derive_key(&password, &key_salt);  // Returns [u8; 32]
```

## Testing

**Rust Unit Tests** (in `encryption_tests.rs`):
```rust
#[test]
fn test_encrypt_decrypt() {
    let key = encryption::derive_key("password", "salt");
    let encrypted = encryption::encrypt("secret", &key).unwrap();
    let decrypted = encryption::decrypt(&encrypted, &key).unwrap();
    assert_eq!(decrypted, "secret");
}
```

Run with: `cd src-tauri && cargo test`

## Common Pitfalls

1. **Clipboard auto-clear**: After copying sensitive data, clipboard clears in 30 seconds
2. **Auth state**: Check `state.key.lock().unwrap().is_none()` before operations
3. **Soft delete**: Use `deleted_at` column, not actual deletion
4. **Tauri command naming**: Rust `snake_case` maps to frontend `camelCase` args
5. **Async in Tauri**: Commands must be `async` when using SQLx

## Adding New Features

### New Tauri Command
1. Add function in `commands.rs` with `#[tauri::command]`
2. Register in `lib.rs` → `invoke_handler(tauri::generate_handler![...])`
3. Call from frontend: `invoke("command_name", { args })`

### New React Component
1. Create in `src/components/`
2. Use existing UI primitives from `src/components/ui/`
3. Follow existing patterns for state, loading, error handling

### New Database Field
1. Create migration in `src-tauri/migrations/`
2. Update relevant structs in `commands.rs`
3. Update frontend types in `store/index.ts`
