import { useState, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '../store';
import { translations } from '@/lib/i18n';
import {
    Loader2,
    Lock,
    Upload,
    Download,
    Check,
    X,
    Trash2,
    FolderOpen,
    AlertTriangle,
    ChevronDown,
    ChevronRight,
    Share2,
    Eye,
    EyeOff,
    RefreshCw,
} from 'lucide-react';
import { cn } from '@/lib/utils';
import { backupKindLabel, type BackupInfo, type TranslationBundle } from '@/lib/backup';
import { save, open } from '@tauri-apps/plugin-dialog';
import { writeTextFile } from '@tauri-apps/plugin-fs';
import { getVersion } from '@tauri-apps/api/app';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { useUpdater } from '@/hooks/useUpdater';

/** Matches `MAX_REJECTED_DETAIL` in the Rust importer; the backend caps there. */
const MAX_REJECTED_ROWS = 200;

interface ImportResult {
    imported: number;
    skipped: number;
    duplicates: number;
    /** Per-row detail, capped at 200 by the backend. Absent on older builds. */
    rejected?: RejectedRow[];
}

/** One CSV record the importer refused, with the reason it was refused. */
interface RejectedRow {
    line: number;
    reason: string;
    title: string;
    username?: string | null;
    url?: string | null;
}

interface ImportPreviewItem {
    title: string;
    username?: string;
    url?: string;
    category?: string;
    hasTotp: boolean;
}

interface ImportPreviewError {
    row: number;
    message: string;
}

interface ImportPreview {
    valid: ImportPreviewItem[];
    errors: ImportPreviewError[];
}

type PendingImport =
    | { kind: 'csv'; path: string; preview: ImportPreview }
    | { kind: 'handover'; path: string; passphrase: string; preview: ImportPreview };

export interface SettingsProps {
    onOpenHandover?: () => void;
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
    return (
        <div className="mb-8">
            <h3 className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground mb-2 px-3">
                {title}
            </h3>
            <div className="border border-border rounded-md bg-card row-divider">{children}</div>
        </div>
    );
}

function Row({
    label,
    hint,
    children,
}: {
    label: string;
    hint?: string;
    children?: React.ReactNode;
}) {
    return (
        <div className="flex items-center justify-between px-4 py-3 gap-4">
            <div className="min-w-0">
                <div className="text-[13px] text-foreground">{label}</div>
                {hint && <div className="text-[12px] text-muted-foreground mt-0.5">{hint}</div>}
            </div>
            <div className="flex-shrink-0">{children}</div>
        </div>
    );
}

/**
 * Turn the importer's machine token into a sentence. Unknown tokens are shown
 * verbatim so a newer Rust side still says *something* instead of rendering an
 * empty cell.
 */
function importRejectReason(token: string, t: TranslationBundle): string {
    switch (token) {
        case 'duplicate':
            return t.settings.import_reason_duplicate;
        case 'malformed':
            return t.settings.import_reason_malformed;
        case 'missing-title':
            return t.settings.import_reason_missing_title;
        case 'missing-password':
            return t.settings.import_reason_missing_password;
        default:
            return t.settings.import_reason_unknown.replace('{reason}', token);
    }
}

export default function Settings({ onOpenHandover }: SettingsProps) {
    const language = useAppStore((state) => state.language);
    const setLanguage = useAppStore((state) => state.setLanguage);
    const autoLockDuration = useAppStore((state) => state.autoLockDuration);
    const setAutoLockDuration = useAppStore((state) => state.setAutoLockDuration);
    const clipboardClearDuration = useAppStore((state) => state.clipboardClearDuration);
    const setClipboardClearDuration = useAppStore((state) => state.setClipboardClearDuration);
    const autoBackupInterval = useAppStore((state) => state.autoBackupInterval);
    const setAutoBackupInterval = useAppStore((state) => state.setAutoBackupInterval);
    const autoCheckUpdates = useAppStore((state) => state.autoCheckUpdates);
    const setAutoCheckUpdates = useAppStore((state) => state.setAutoCheckUpdates);
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const t = translations[language];
    const {
        status: updateStatus,
        currentVersion: updaterVersion,
        availableVersion,
        error: updateError,
        checkForUpdates,
        openUpdateModal,
    } = useUpdater();

    const [processing, setProcessing] = useState(false);
    const [showChangePassword, setShowChangePassword] = useState(false);
    const [changePwdForm, setChangePwdForm] = useState({ old: '', new: '', confirm: '' });
    const [changePwdError, setChangePwdError] = useState('');
    const [backupList, setBackupList] = useState<BackupInfo[]>([]);
    const [importPreview, setImportPreview] = useState<PendingImport | null>(null);
    // The toast carries the counts, but "60 skipped" is not actionable on its
    // own — this holds the refused rows so the user can see which ones.
    const [rejectedImport, setRejectedImport] = useState<ImportResult | null>(null);
    const [showRejectedDetails, setShowRejectedDetails] = useState(true);
    const [showExportConfirm, setShowExportConfirm] = useState(false);
    const [appVersion, setAppVersion] = useState('');
    const [handoverPath, setHandoverPath] = useState<string | null>(null);
    const [handoverPassphrase, setHandoverPassphrase] = useState('');
    const [showHandoverPassphrase, setShowHandoverPassphrase] = useState(false);
    const [handoverError, setHandoverError] = useState('');
    const [handoverUnlocking, setHandoverUnlocking] = useState(false);

    const rejectedRows = rejectedImport?.rejected ?? [];
    const rejectedTotal = (rejectedImport?.skipped ?? 0) + (rejectedImport?.duplicates ?? 0);
    // The rows are capped by the backend, so the list can silently stop short of
    // the counts; say so rather than letting the user assume these were all.
    const rejectedCapped =
        rejectedRows.length > MAX_REJECTED_ROWS || rejectedRows.length < rejectedTotal;

    const displayedVersion = updaterVersion || appVersion;
    const updaterBusy =
        updateStatus === 'checking' ||
        updateStatus === 'downloading' ||
        updateStatus === 'installing' ||
        updateStatus === 'restarting';
    const updateStatusHint =
        updateStatus === 'checking'
            ? t.updater.checking
            : updateStatus === 'up-to-date'
              ? t.updater.up_to_date.replace('{version}', displayedVersion)
              : updateStatus === 'not-configured'
                ? t.updater.settings_not_configured
                : updateStatus === 'error'
                  ? t.updater.error_check.replace('{error}', updateError || '')
                  : null;
    const handoverFileName = handoverPath ? handoverPath.split(/[\\/]/).pop() || handoverPath : '';

    useEffect(() => {
        invoke<BackupInfo[]>('list_backups').then(setBackupList).catch(console.error);
        getVersion()
            .then(setAppVersion)
            .catch(() => setAppVersion(''));
    }, []);

    const handleChangePassword = async () => {
        if (changePwdForm.new.length < 8) {
            setChangePwdError(t.settings.password_too_short);
            return;
        }
        if (changePwdForm.new !== changePwdForm.confirm) {
            setChangePwdError(t.settings.password_mismatch);
            return;
        }
        setProcessing(true);
        setChangePwdError('');
        try {
            await invoke('change_master_password', {
                oldPassword: changePwdForm.old,
                newPassword: changePwdForm.new,
            });
            toast.success(t.settings.password_changed);
            setShowChangePassword(false);
            setChangePwdForm({ old: '', new: '', confirm: '' });
        } catch (e) {
            setChangePwdError(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const handleExport = () => {
        // Exporting writes every password to an unencrypted file, so require an
        // explicit confirmation before anything touches the disk.
        setShowExportConfirm(true);
    };

    const doExport = async () => {
        setShowExportConfirm(false);
        setProcessing(true);
        try {
            const csvData = await invoke<string>('export_entries');
            const filePath = await save({
                defaultPath: t.settings.export_filename,
                filters: [{ name: 'CSV', extensions: ['csv'] }],
            });
            if (filePath) {
                await writeTextFile(filePath, csvData);
                toast.success(t.settings.export_success);
            }
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const handleImport = async () => {
        setProcessing(true);
        try {
            const filePath = await open({
                multiple: false,
                filters: [{ name: 'CSV', extensions: ['csv'] }],
            });
            if (filePath) {
                // Send the path; backend reads the file and parses. Avoids the
                // double IPC copy of a potentially-large CSV.
                const preview = await invoke<ImportPreview>('preview_import_csv', {
                    path: filePath,
                });
                setImportPreview({ kind: 'csv', path: filePath, preview });
            }
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const handlePickHandover = async () => {
        setProcessing(true);
        try {
            const filePath = await open({
                multiple: false,
                filters: [{ name: 'Glyph Handover HTML', extensions: ['html', 'htm'] }],
            });
            if (filePath) {
                setHandoverPath(filePath);
                setHandoverPassphrase('');
                setShowHandoverPassphrase(false);
                setHandoverError('');
            }
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const closeHandoverPassphrase = () => {
        if (handoverUnlocking) return;
        setHandoverPath(null);
        setHandoverPassphrase('');
        setShowHandoverPassphrase(false);
        setHandoverError('');
    };

    const handleUnlockHandover = async () => {
        if (!handoverPath || handoverUnlocking) return;
        setHandoverUnlocking(true);
        setHandoverError('');
        try {
            const path = handoverPath;
            const passphrase = handoverPassphrase;
            const preview = await invoke<ImportPreview>('preview_import_handover', {
                path,
                passphrase,
            });
            setHandoverPath(null);
            setHandoverPassphrase('');
            setShowHandoverPassphrase(false);
            setHandoverError('');
            setImportPreview({ kind: 'handover', path, passphrase, preview });
        } catch (e) {
            const message = String(e);
            const lower = message.toLowerCase();
            if (
                lower.includes('invalidhandoverpassphrase') ||
                lower.includes('decrypt') ||
                lower.includes('passphrase')
            ) {
                setHandoverError(t.handover.import_handover_wrong_pass);
            } else {
                setHandoverError(message);
            }
        } finally {
            setHandoverUnlocking(false);
        }
    };

    const closeImportPreview = () => {
        if (processing) return;
        setImportPreview(null);
    };

    const handleConfirmImport = async () => {
        if (!importPreview) return;
        const pending = importPreview;
        setProcessing(true);
        try {
            const result =
                pending.kind === 'handover'
                    ? await invoke<ImportResult>('import_handover', {
                          path: pending.path,
                          passphrase: pending.passphrase,
                      })
                    : await invoke<ImportResult>('import_csv', { path: pending.path });
            toast.success(
                t.settings.import_result
                    .replace('{imported}', String(result.imported ?? 0))
                    .replace('{skipped}', String(result.skipped ?? 0))
                    .replace('{duplicates}', String(result.duplicates ?? 0))
            );
            // Dropping the pending import also drops any temporary passphrase.
            setImportPreview(null);
            // The preview is gone, so the refused rows need their own panel —
            // otherwise the only trace of them is a number in a toast.
            if ((result.rejected ?? []).length > 0) {
                setShowRejectedDetails(true);
                setRejectedImport(result);
            }
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const handleBackupNow = async () => {
        setProcessing(true);
        try {
            await invoke('create_backup');
            toast.success(t.settings.backup_success);
            const list = await invoke<BackupInfo[]>('list_backups');
            setBackupList(list);
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    return (
        <div className="max-w-xl mx-auto pb-12">
            <Section title={t.settings.section_general}>
                <Row label={t.sidebar.language}>
                    <div className="flex border border-border rounded-md overflow-hidden">
                        <button
                            className={cn(
                                'px-3 h-7 text-[12px]',
                                language === 'en'
                                    ? 'bg-foreground text-background'
                                    : 'text-muted-foreground hover:text-foreground'
                            )}
                            onClick={() => setLanguage('en')}
                        >
                            English
                        </button>
                        <button
                            className={cn(
                                'px-3 h-7 text-[12px] border-l border-border',
                                language === 'zh'
                                    ? 'bg-foreground text-background'
                                    : 'text-muted-foreground hover:text-foreground'
                            )}
                            onClick={() => setLanguage('zh')}
                        >
                            中文
                        </button>
                    </div>
                </Row>
            </Section>

            <Section title={t.settings.section_security}>
                <Row label={t.settings.auto_lock} hint={t.settings.auto_lock_hint}>
                    <select
                        className="bg-transparent border border-border rounded-md px-2 h-7 text-[12px] outline-none focus:ring-1.5 focus:ring-ring focus:ring-offset-2 focus:ring-offset-background"
                        value={autoLockDuration}
                        onChange={(e) => setAutoLockDuration(Number(e.target.value))}
                    >
                        <option value={1 * 60 * 1000}>{t.settings.lock_1min}</option>
                        <option value={5 * 60 * 1000}>{t.settings.lock_5min}</option>
                        <option value={15 * 60 * 1000}>{t.settings.lock_15min}</option>
                        <option value={60 * 60 * 1000}>{t.settings.lock_1hour}</option>
                        <option value={0}>{t.settings.lock_never}</option>
                    </select>
                </Row>
                <Row label={t.settings.clipboard_clear} hint={t.settings.clipboard_clear_hint}>
                    <select
                        className="bg-transparent border border-border rounded-md px-2 h-7 text-[12px] outline-none focus:ring-1.5 focus:ring-ring focus:ring-offset-2 focus:ring-offset-background"
                        value={clipboardClearDuration}
                        onChange={(e) => setClipboardClearDuration(Number(e.target.value))}
                    >
                        <option value={10 * 1000}>{t.settings.clipboard_10s}</option>
                        <option value={30 * 1000}>{t.settings.clipboard_30s}</option>
                        <option value={60 * 1000}>{t.settings.clipboard_60s}</option>
                        <option value={2 * 60 * 1000}>{t.settings.clipboard_2min}</option>
                        <option value={0}>{t.settings.clipboard_never}</option>
                    </select>
                </Row>
                <Row label={t.settings.change_password}>
                    <Button
                        variant="outline"
                        size="sm"
                        className="h-7 px-3 text-[12px]"
                        onClick={() => setShowChangePassword(true)}
                    >
                        <Lock className="h-3 w-3 mr-1.5" />
                        {t.settings.change_password}
                    </Button>
                </Row>
            </Section>

            <Section title={t.settings.section_data}>
                <Row label={t.settings.import_csv} hint={t.settings.import_csv_hint}>
                    <Button
                        variant="outline"
                        size="sm"
                        className="h-7 px-3 text-[12px]"
                        onClick={handleImport}
                        disabled={processing}
                    >
                        <Upload className="h-3 w-3 mr-1.5" /> {t.settings.import_button}
                    </Button>
                </Row>
                <Row label={t.settings.export_csv} hint={t.settings.export_csv_hint}>
                    <Button
                        variant="outline"
                        size="sm"
                        className="h-7 px-3 text-[12px]"
                        onClick={handleExport}
                        disabled={processing}
                    >
                        <Download className="h-3 w-3 mr-1.5" /> {t.settings.export_button}
                    </Button>
                </Row>
                <Row label={t.settings.handover_export} hint={t.settings.handover_export_hint}>
                    <Button
                        variant="outline"
                        size="sm"
                        className="h-7 px-3 text-[12px]"
                        onClick={() => onOpenHandover?.()}
                        disabled={processing}
                    >
                        <Share2 className="h-3 w-3 mr-1.5" /> {t.settings.handover_button}
                    </Button>
                </Row>
                <Row label={t.handover.import_handover} hint={t.handover.import_handover_hint}>
                    <Button
                        variant="outline"
                        size="sm"
                        className="h-7 px-3 text-[12px]"
                        onClick={() => void handlePickHandover()}
                        disabled={processing}
                    >
                        <Upload className="h-3 w-3 mr-1.5" /> {t.settings.import_button}
                    </Button>
                </Row>
            </Section>

            <Section title={t.settings.section_backup}>
                <Row label={t.settings.backup_interval} hint={t.settings.backup_interval_hint}>
                    <select
                        className="bg-transparent border border-border rounded-md px-2 h-7 text-[12px] outline-none focus:ring-1.5 focus:ring-ring focus:ring-offset-2 focus:ring-offset-background"
                        value={autoBackupInterval}
                        onChange={(e) => setAutoBackupInterval(Number(e.target.value))}
                    >
                        <option value={0}>{t.settings.backup_off}</option>
                        <option value={15 * 60 * 1000}>{t.settings.backup_15min}</option>
                        <option value={30 * 60 * 1000}>{t.settings.backup_30min}</option>
                        <option value={60 * 60 * 1000}>{t.settings.backup_1hour}</option>
                        <option value={6 * 60 * 60 * 1000}>{t.settings.backup_6hour}</option>
                        <option value={24 * 60 * 60 * 1000}>{t.settings.backup_24hour}</option>
                    </select>
                </Row>
                <Row label={t.settings.backup_now}>
                    <Button
                        variant="outline"
                        size="sm"
                        className="h-7 px-3 text-[12px]"
                        onClick={handleBackupNow}
                        disabled={processing}
                    >
                        {processing ? (
                            <Loader2 className="h-3 w-3 animate-spin mr-1.5" />
                        ) : (
                            <Upload className="h-3 w-3 mr-1.5" />
                        )}
                        {t.settings.backup_now}
                    </Button>
                </Row>
                <div className="px-4 py-3">
                    <div className="flex items-center justify-between mb-2">
                        <div className="text-[12px] text-muted-foreground">
                            {t.settings.backup_list}
                        </div>
                        <button
                            type="button"
                            className="text-[11px] text-muted-foreground hover:text-foreground inline-flex items-center gap-1 transition-colors"
                            onClick={async () => {
                                try {
                                    await invoke('open_backup_dir');
                                } catch (e) {
                                    toast.error(String(e));
                                }
                            }}
                        >
                            <FolderOpen className="h-3 w-3" />
                            {t.settings.backup_show_in_finder}
                        </button>
                    </div>
                    {backupList.length === 0 ? (
                        <div className="text-[12px] text-muted-foreground/60 py-3 text-center">
                            {t.settings.no_backups}
                        </div>
                    ) : (
                        <div className="space-y-1 max-h-56 overflow-y-auto">
                            {backupList.map((backup) => (
                                <div
                                    key={backup.filename}
                                    className="flex items-center justify-between gap-3 py-1.5 group"
                                >
                                    <div className="min-w-0 flex-1">
                                        <div className="flex items-center gap-1.5 min-w-0">
                                            <div className="text-[12px] font-mono truncate text-foreground">
                                                {backup.filename}
                                            </div>
                                            {backupKindLabel(backup.kind, t) && (
                                                <span className="text-[10px] text-muted-foreground bg-muted rounded px-1.5 py-0.5 shrink-0 whitespace-nowrap">
                                                    {backupKindLabel(backup.kind, t)}
                                                </span>
                                            )}
                                        </div>
                                        <div className="text-[11px] text-muted-foreground">
                                            {backup.modified} · {(backup.size / 1024).toFixed(1)} KB
                                        </div>
                                    </div>
                                    <div className="flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity">
                                        <Button
                                            variant="ghost"
                                            size="sm"
                                            className="h-6 px-2 text-[11px]"
                                            onClick={async () => {
                                                if (confirm(t.settings.backup_restore_confirm)) {
                                                    try {
                                                        await invoke('restore_backup', {
                                                            filename: backup.filename,
                                                        });
                                                        toast.success(
                                                            t.settings.backup_restore_success
                                                        );
                                                        // The restore replaces the vault file, so the
                                                        // in-memory key no longer matches anything:
                                                        // force a clean logout / re-login.
                                                        try {
                                                            await invoke('logout');
                                                        } catch {
                                                            /* already locked */
                                                        }
                                                        setAuthenticated(false);
                                                    } catch (e) {
                                                        toast.error(String(e));
                                                        // The backend locks the vault even when the
                                                        // restore is rejected (it closed the pool, so a
                                                        // surviving key would be a lie). Mirror that
                                                        // here, otherwise the UI stays "unlocked" and
                                                        // every later action fails with Unauthorized.
                                                        try {
                                                            await invoke('logout');
                                                        } catch {
                                                            /* already locked */
                                                        }
                                                        setAuthenticated(false);
                                                    }
                                                }
                                            }}
                                        >
                                            {t.settings.backup_restore}
                                        </Button>
                                        <Button
                                            variant="ghost"
                                            size="icon"
                                            className="h-6 w-6 text-muted-foreground hover:text-destructive"
                                            title={t.settings.backup_delete}
                                            onClick={async () => {
                                                if (confirm(t.settings.backup_delete_confirm)) {
                                                    try {
                                                        await invoke('delete_backup', {
                                                            filename: backup.filename,
                                                        });
                                                        toast.success(
                                                            t.settings.backup_delete_success
                                                        );
                                                        const list =
                                                            await invoke<BackupInfo[]>(
                                                                'list_backups'
                                                            );
                                                        setBackupList(list);
                                                    } catch (e) {
                                                        toast.error(String(e));
                                                    }
                                                }
                                            }}
                                        >
                                            <Trash2 className="h-3 w-3" />
                                        </Button>
                                    </div>
                                </div>
                            ))}
                        </div>
                    )}
                </div>
            </Section>

            <Section title={t.updater.settings_section}>
                <Row
                    label={t.updater.settings_auto_check}
                    hint={t.updater.settings_auto_check_hint}
                >
                    <button
                        type="button"
                        role="switch"
                        aria-checked={autoCheckUpdates}
                        aria-label={t.updater.settings_auto_check}
                        onClick={() => setAutoCheckUpdates(!autoCheckUpdates)}
                        className={cn(
                            'relative inline-flex h-5 w-9 items-center rounded-full border transition-colors outline-none focus-visible:ring-1.5 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background',
                            autoCheckUpdates ? 'bg-brand border-brand' : 'bg-muted border-border'
                        )}
                    >
                        <span
                            className={cn(
                                'inline-block h-3.5 w-3.5 rounded-full bg-background shadow-sm transition-transform',
                                autoCheckUpdates ? 'translate-x-[18px]' : 'translate-x-[2px]'
                            )}
                        />
                    </button>
                </Row>
                <div className="flex items-center justify-between gap-4 px-4 py-3">
                    <div className="min-w-0">
                        <div className="text-[13px] text-foreground">
                            v{displayedVersion || '…'}
                        </div>
                        {updateStatusHint && (
                            <div className="mt-0.5 text-[12px] text-muted-foreground">
                                {updateStatusHint}
                            </div>
                        )}
                        {updateStatus === 'available' && availableVersion && (
                            <button
                                type="button"
                                onClick={openUpdateModal}
                                className="mt-1 inline-flex items-center gap-1 text-[12px] font-medium text-brand hover:underline"
                            >
                                <Download className="h-3 w-3" />
                                {t.updater.button_update.replace('{version}', availableVersion)}
                            </button>
                        )}
                    </div>
                    <div className="flex-shrink-0">
                        <Button
                            variant="outline"
                            size="sm"
                            className="h-7 px-3 text-[12px]"
                            onClick={() => void checkForUpdates(true)}
                            disabled={updaterBusy}
                        >
                            {updateStatus === 'checking' ? (
                                <Loader2 className="h-3 w-3 mr-1.5 animate-spin" />
                            ) : (
                                <RefreshCw className="h-3 w-3 mr-1.5" />
                            )}
                            {t.updater.settings_check_now}
                        </Button>
                    </div>
                </div>
            </Section>

            {showChangePassword && (
                <div
                    className="fixed inset-0 z-50 bg-background/80 flex items-center justify-center p-4"
                    onClick={() => setShowChangePassword(false)}
                >
                    <div
                        className="bg-card border border-border rounded-lg w-full max-w-sm p-5"
                        onClick={(e) => e.stopPropagation()}
                    >
                        <div className="flex items-center justify-between mb-4">
                            <h3 className="text-[14px] font-semibold">
                                {t.settings.change_password}
                            </h3>
                            <Button
                                variant="ghost"
                                size="icon"
                                className="h-6 w-6 text-muted-foreground"
                                onClick={() => setShowChangePassword(false)}
                            >
                                <X className="h-3.5 w-3.5" />
                            </Button>
                        </div>
                        <div className="space-y-3">
                            <div>
                                <label className="text-[11px] text-muted-foreground block mb-1">
                                    {t.settings.old_password}
                                </label>
                                <Input
                                    type="password"
                                    value={changePwdForm.old}
                                    onChange={(e) =>
                                        setChangePwdForm({ ...changePwdForm, old: e.target.value })
                                    }
                                    className="h-8"
                                />
                            </div>
                            <div>
                                <label className="text-[11px] text-muted-foreground block mb-1">
                                    {t.settings.new_password}
                                </label>
                                <Input
                                    type="password"
                                    value={changePwdForm.new}
                                    onChange={(e) =>
                                        setChangePwdForm({ ...changePwdForm, new: e.target.value })
                                    }
                                    className="h-8"
                                />
                            </div>
                            <div>
                                <label className="text-[11px] text-muted-foreground block mb-1">
                                    {t.settings.confirm_password}
                                </label>
                                <Input
                                    type="password"
                                    value={changePwdForm.confirm}
                                    onChange={(e) =>
                                        setChangePwdForm({
                                            ...changePwdForm,
                                            confirm: e.target.value,
                                        })
                                    }
                                    className="h-8"
                                />
                            </div>
                            {changePwdError && (
                                <p className="text-[12px] text-destructive">{changePwdError}</p>
                            )}
                            <div className="flex justify-end gap-1.5 pt-1">
                                <Button
                                    variant="ghost"
                                    size="sm"
                                    onClick={() => setShowChangePassword(false)}
                                >
                                    {t.detail.button_cancel}
                                </Button>
                                <Button
                                    size="sm"
                                    onClick={handleChangePassword}
                                    disabled={processing}
                                >
                                    {processing ? (
                                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                    ) : (
                                        <>
                                            <Check className="h-3.5 w-3.5 mr-1.5" />
                                            {t.create.button_save}
                                        </>
                                    )}
                                </Button>
                            </div>
                        </div>
                    </div>
                </div>
            )}

            {showExportConfirm && (
                <div
                    className="fixed inset-0 z-50 bg-background/80 flex items-center justify-center p-4"
                    onClick={() => setShowExportConfirm(false)}
                >
                    <div
                        className="bg-card border border-border rounded-lg w-full max-w-sm p-5"
                        onClick={(e) => e.stopPropagation()}
                    >
                        <div className="flex items-start gap-3">
                            <div className="h-8 w-8 rounded-full bg-destructive/10 flex items-center justify-center shrink-0 mt-0.5">
                                <AlertTriangle className="h-4 w-4 text-destructive" />
                            </div>
                            <div className="min-w-0">
                                <h3 className="text-[14px] font-semibold">
                                    {t.settings.export_confirm_title}
                                </h3>
                                <p className="text-[12.5px] text-muted-foreground mt-1.5 leading-relaxed">
                                    {t.settings.export_confirm_message}
                                </p>
                            </div>
                        </div>
                        <div className="flex justify-end gap-1.5 pt-4">
                            <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => setShowExportConfirm(false)}
                            >
                                {t.detail.button_cancel}
                            </Button>
                            <Button
                                variant="destructive"
                                size="sm"
                                onClick={doExport}
                                disabled={processing}
                            >
                                {processing ? (
                                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                ) : (
                                    <>
                                        <Download className="h-3.5 w-3.5 mr-1.5" />
                                        {t.settings.export_confirm_action}
                                    </>
                                )}
                            </Button>
                        </div>
                    </div>
                </div>
            )}

            {handoverPath && (
                <div
                    className="fixed inset-0 z-50 bg-background/80 flex items-center justify-center p-4"
                    onClick={closeHandoverPassphrase}
                >
                    <div
                        className="bg-card border border-border rounded-lg w-full max-w-sm p-5"
                        onClick={(e) => e.stopPropagation()}
                    >
                        <div className="flex items-center justify-between mb-4">
                            <h3 className="text-[14px] font-semibold">
                                {t.handover.import_handover_passphrase_title}
                            </h3>
                            <Button
                                variant="ghost"
                                size="icon"
                                className="h-6 w-6 text-muted-foreground"
                                onClick={closeHandoverPassphrase}
                                disabled={handoverUnlocking}
                            >
                                <X className="h-3.5 w-3.5" />
                            </Button>
                        </div>
                        <div className="space-y-3">
                            <p className="text-[12px] text-muted-foreground leading-relaxed">
                                {t.handover.import_handover_passphrase_hint.replace(
                                    '{filename}',
                                    handoverFileName
                                )}
                            </p>
                            <div className="relative">
                                <Input
                                    type={showHandoverPassphrase ? 'text' : 'password'}
                                    value={handoverPassphrase}
                                    onChange={(e) => {
                                        setHandoverPassphrase(e.target.value);
                                        setHandoverError('');
                                    }}
                                    onKeyDown={(e) => {
                                        if (e.key === 'Enter') {
                                            e.preventDefault();
                                            void handleUnlockHandover();
                                        }
                                    }}
                                    placeholder={t.handover.passphrase_placeholder}
                                    autoComplete="off"
                                    spellCheck={false}
                                    className="h-8 pr-8 font-mono"
                                    autoFocus
                                />
                                <button
                                    type="button"
                                    onClick={() => setShowHandoverPassphrase((prev) => !prev)}
                                    className="absolute right-1 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-muted-foreground transition-colors hover:text-foreground"
                                    aria-label={
                                        showHandoverPassphrase
                                            ? t.login.hide_password
                                            : t.login.show_password
                                    }
                                    title={
                                        showHandoverPassphrase
                                            ? t.login.hide_password
                                            : t.login.show_password
                                    }
                                >
                                    {showHandoverPassphrase ? (
                                        <EyeOff className="h-3.5 w-3.5" />
                                    ) : (
                                        <Eye className="h-3.5 w-3.5" />
                                    )}
                                </button>
                            </div>
                            {handoverError && (
                                <p className="text-[12px] text-destructive">{handoverError}</p>
                            )}
                            <div className="flex justify-end gap-1.5 pt-1">
                                <Button
                                    variant="ghost"
                                    size="sm"
                                    onClick={closeHandoverPassphrase}
                                    disabled={handoverUnlocking}
                                >
                                    {t.detail.button_cancel}
                                </Button>
                                <Button
                                    size="sm"
                                    onClick={() => void handleUnlockHandover()}
                                    disabled={handoverUnlocking || !handoverPassphrase}
                                >
                                    {handoverUnlocking ? (
                                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                    ) : (
                                        <>
                                            <Lock className="h-3.5 w-3.5 mr-1.5" />
                                            {t.handover.import_handover_unlock}
                                        </>
                                    )}
                                </Button>
                            </div>
                        </div>
                    </div>
                </div>
            )}

            {importPreview && (
                <div
                    className="fixed inset-0 z-50 bg-background/80 flex items-center justify-center p-4"
                    onClick={closeImportPreview}
                >
                    <div
                        className="bg-card border border-border rounded-lg w-full max-w-lg flex flex-col max-h-[80vh]"
                        onClick={(e) => e.stopPropagation()}
                    >
                        <div className="flex items-center justify-between px-5 py-4 border-b border-border shrink-0">
                            <div>
                                <h3 className="text-[14px] font-semibold">
                                    {t.settings.import_preview_title}
                                </h3>
                                <p className="text-[11.5px] text-muted-foreground mt-0.5">
                                    {t.settings.import_preview_summary
                                        .replace(
                                            '{valid}',
                                            importPreview.preview.valid.length.toString()
                                        )
                                        .replace(
                                            '{errors}',
                                            importPreview.preview.errors.length.toString()
                                        )}
                                </p>
                            </div>
                            <Button
                                variant="ghost"
                                size="icon"
                                className="h-7 w-7 text-muted-foreground"
                                onClick={closeImportPreview}
                                disabled={processing}
                            >
                                <X className="h-3.5 w-3.5" />
                            </Button>
                        </div>

                        <div className="flex-1 overflow-y-auto px-5 py-3 space-y-4">
                            {importPreview.preview.errors.length > 0 && (
                                <div>
                                    <div className="text-[11px] font-medium uppercase tracking-wider text-destructive mb-1.5">
                                        {t.settings.import_preview_errors} ·{' '}
                                        {importPreview.preview.errors.length}
                                    </div>
                                    <div className="space-y-0.5 border border-destructive/20 rounded-md bg-destructive/5 p-2">
                                        {importPreview.preview.errors.map((err) => (
                                            <div key={err.row} className="text-[12px] flex gap-2">
                                                <span className="text-destructive font-mono shrink-0">
                                                    L{err.row}
                                                </span>
                                                <span className="text-foreground/80">
                                                    {err.message}
                                                </span>
                                            </div>
                                        ))}
                                    </div>
                                </div>
                            )}

                            {importPreview.preview.valid.length > 0 ? (
                                <div>
                                    <div className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground mb-1.5">
                                        {t.settings.import_preview_valid} ·{' '}
                                        {importPreview.preview.valid.length}
                                    </div>
                                    <div className="border border-border rounded-md divide-y divide-border">
                                        {importPreview.preview.valid.map((item, i) => (
                                            <div
                                                key={i}
                                                className="px-3 py-2 flex items-baseline justify-between gap-3"
                                            >
                                                <div className="min-w-0 flex-1">
                                                    <div className="text-[13px] truncate text-foreground">
                                                        {item.title}
                                                    </div>
                                                    {(item.username || item.url) && (
                                                        <div className="text-[11.5px] text-muted-foreground truncate">
                                                            {item.username || item.url}
                                                        </div>
                                                    )}
                                                </div>
                                                {item.hasTotp && (
                                                    <span className="text-[10px] text-brand bg-brand-soft rounded px-1.5 py-0.5 shrink-0 font-mono">
                                                        2FA
                                                    </span>
                                                )}
                                            </div>
                                        ))}
                                    </div>
                                </div>
                            ) : (
                                <div className="text-[12px] text-muted-foreground text-center py-4">
                                    {t.settings.import_preview_empty}
                                </div>
                            )}
                        </div>

                        <div className="flex justify-end gap-1.5 px-5 py-3 border-t border-border shrink-0">
                            <Button
                                variant="ghost"
                                size="sm"
                                disabled={processing}
                                onClick={closeImportPreview}
                            >
                                {t.detail.button_cancel}
                            </Button>
                            <Button
                                size="sm"
                                disabled={processing || importPreview.preview.valid.length === 0}
                                onClick={handleConfirmImport}
                            >
                                {processing ? (
                                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                ) : (
                                    <>
                                        <Upload className="h-3.5 w-3.5 mr-1.5" />
                                        {t.settings.import_preview_confirm.replace(
                                            '{count}',
                                            importPreview.preview.valid.length.toString()
                                        )}
                                    </>
                                )}
                            </Button>
                        </div>
                    </div>
                </div>
            )}

            {rejectedImport && (
                <div
                    className="fixed inset-0 z-50 bg-background/80 flex items-center justify-center p-4"
                    onClick={() => setRejectedImport(null)}
                >
                    <div
                        className="bg-card border border-border rounded-lg w-full max-w-lg flex flex-col max-h-[80vh]"
                        onClick={(e) => e.stopPropagation()}
                    >
                        <div className="flex items-center justify-between px-5 py-4 border-b border-border shrink-0">
                            <div>
                                <h3 className="text-[14px] font-semibold">
                                    {t.settings.import_rejected_title}
                                </h3>
                                <p className="text-[11.5px] text-muted-foreground mt-0.5">
                                    {t.settings.import_rejected_subtitle}
                                </p>
                            </div>
                            <Button
                                variant="ghost"
                                size="icon"
                                className="h-7 w-7 text-muted-foreground"
                                onClick={() => setRejectedImport(null)}
                            >
                                <X className="h-3.5 w-3.5" />
                            </Button>
                        </div>

                        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-3">
                            <p className="text-[12px] text-muted-foreground">
                                {t.settings.import_result
                                    .replace('{imported}', String(rejectedImport.imported ?? 0))
                                    .replace('{skipped}', String(rejectedImport.skipped ?? 0))
                                    .replace(
                                        '{duplicates}',
                                        String(rejectedImport.duplicates ?? 0)
                                    )}
                            </p>

                            <div>
                                <button
                                    type="button"
                                    className="flex items-center gap-1 text-[11px] font-medium uppercase tracking-wider text-muted-foreground hover:text-foreground transition-colors"
                                    onClick={() => setShowRejectedDetails((v) => !v)}
                                    aria-expanded={showRejectedDetails}
                                >
                                    {showRejectedDetails ? (
                                        <ChevronDown className="h-3 w-3" />
                                    ) : (
                                        <ChevronRight className="h-3 w-3" />
                                    )}
                                    {t.settings.import_rejected_details.replace(
                                        '{count}',
                                        String(rejectedRows.length)
                                    )}
                                </button>

                                {showRejectedDetails && (
                                    <div className="mt-2 space-y-0.5 border border-border rounded-md divide-y divide-border">
                                        {rejectedRows.slice(0, MAX_REJECTED_ROWS).map((row, i) => (
                                            <div key={`${row.line}-${i}`} className="px-3 py-2">
                                                <div className="flex items-baseline justify-between gap-2">
                                                    <div className="text-[12.5px] truncate text-foreground">
                                                        {row.title ||
                                                            t.settings.import_rejected_untitled}
                                                    </div>
                                                    <span className="text-[10px] text-muted-foreground font-mono shrink-0">
                                                        {t.settings.import_rejected_line.replace(
                                                            '{line}',
                                                            String(row.line)
                                                        )}
                                                    </span>
                                                </div>
                                                {(row.username || row.url) && (
                                                    <div className="text-[11.5px] text-muted-foreground truncate mt-0.5">
                                                        {[row.username, row.url]
                                                            .filter(Boolean)
                                                            .join(' · ')}
                                                    </div>
                                                )}
                                                <div className="text-[11.5px] text-destructive/90 mt-0.5">
                                                    {importRejectReason(row.reason, t)}
                                                </div>
                                            </div>
                                        ))}
                                    </div>
                                )}

                                {rejectedCapped && (
                                    <p className="text-[11px] text-muted-foreground/70 mt-1.5">
                                        {t.settings.import_rejected_capped}
                                    </p>
                                )}
                            </div>
                        </div>

                        <div className="flex justify-end px-5 py-3 border-t border-border shrink-0">
                            <Button size="sm" onClick={() => setRejectedImport(null)}>
                                {t.common.close}
                            </Button>
                        </div>
                    </div>
                </div>
            )}

            <div className="text-center text-[11px] text-muted-foreground/50 pt-8 font-mono">
                Glyph{appVersion ? ` v${appVersion}` : ''}
            </div>
        </div>
    );
}
