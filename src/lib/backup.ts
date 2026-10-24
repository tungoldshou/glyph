import { translations } from './i18n';

/** `translations[language]` — en and zh share exactly the same key set. */
export type TranslationBundle = (typeof translations)['en'];

/** `regular` | `pre_restore` | `pre_sqlcipher` | `pre_rekey` in the Rust side. */
export type BackupKind = 'regular' | 'pre_restore' | 'pre_sqlcipher' | 'pre_rekey';

/** Payload returned by `list_backups` and `list_backups_for_recovery`. */
export interface BackupInfo {
    filename: string;
    size: number;
    modified: string;
    kind?: BackupKind;
    /**
     * Server-side verdict from the backup header check. Only
     * `list_backups_for_recovery` fills this in; a missing value means the
     * backend did not judge the file and the caller should let it try.
     */
    restorable?: boolean;
}

/**
 * Localized badge for snapshots that have a provenance, e.g. the copy taken
 * before a restore. `regular` (and legacy backups without a kind) need no
 * badge, hence the empty string.
 */
export function backupKindLabel(kind: BackupKind | undefined, t: TranslationBundle): string {
    switch (kind) {
        case 'pre_restore':
            return t.settings.backup_kind_pre_restore;
        case 'pre_sqlcipher':
            return t.settings.backup_kind_pre_sqlcipher;
        case 'pre_rekey':
            return t.settings.backup_kind_pre_rekey;
        default:
            return '';
    }
}

/** Human-readable size for a snapshot file (B / KB / MB). */
export function formatBackupSize(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes < 0) return '—';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * Whether the recovery endpoint will accept this snapshot. Backends that do not
 * return the field at all are treated as "unknown, let it try".
 */
export function isBackupRestorable(backup: BackupInfo): boolean {
    return backup.restorable !== false;
}
