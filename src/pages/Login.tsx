import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '../store';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import {
    AlertTriangle,
    ArchiveRestore,
    ArrowRight,
    Check,
    Eye,
    EyeOff,
    ArrowBigUp,
    Loader2,
    RotateCw,
    X,
} from 'lucide-react';
import { translations } from '@/lib/i18n';
import { toast } from 'sonner';
import { checkPasswordStrength } from '@/lib/password';
import { cn } from '@/lib/utils';
import { useCapsLock } from '@/hooks/useCapsLock';
import { UpdateTriggerButton } from '@/components/UpdateBanner';
import {
    backupKindLabel,
    formatBackupSize,
    isBackupRestorable,
    type BackupInfo,
} from '@/lib/backup';

interface LoginProps {
    isSetup: boolean;
    onSuccess: () => void;
}

export default function Login({ isSetup, onSuccess }: LoginProps) {
    const [password, setPassword] = useState('');
    const [confirm, setConfirm] = useState('');
    const [showPassword, setShowPassword] = useState(false);
    const [error, setError] = useState('');
    const [vaultCorrupted, setVaultCorrupted] = useState(false);
    const [loading, setLoading] = useState(false);
    const [statusMsg, setStatusMsg] = useState('');
    // Disaster recovery: the vault is locked here, which is the only state in
    // which a snapshot can replace it without first unlocking the old vault.
    const [showRestore, setShowRestore] = useState(false);
    const [restoreBackups, setRestoreBackups] = useState<BackupInfo[]>([]);
    const [restoreLoading, setRestoreLoading] = useState(false);
    const [restoreListError, setRestoreListError] = useState('');
    const [restoreTarget, setRestoreTarget] = useState<BackupInfo | null>(null);
    const [restoring, setRestoring] = useState(false);
    const [restoreError, setRestoreError] = useState('');
    const [restoredFile, setRestoredFile] = useState('');
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const language = useAppStore((state) => state.language);
    const t = translations[language];

    const strength = isSetup ? checkPasswordStrength(password) : 0;
    const strengthLabels = [
        t.login.strength_weak,
        t.login.strength_fair,
        t.login.strength_good,
        t.login.strength_strong,
    ];
    const capsLock = useCapsLock();

    const handleSubmit = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!password) return;

        if (isSetup) {
            if (password.length < 8) {
                setError(t.login.error_too_short);
                return;
            }
            if (password !== confirm) {
                setError(t.login.error_mismatch);
                return;
            }
        }

        setLoading(true);
        setError('');
        setVaultCorrupted(false);
        setStatusMsg('');

        try {
            if (isSetup) {
                await invoke('register_user', { password });
                onSuccess();
                return;
            }

            const success = await invoke('login', { password });
            if (!success) {
                setError(t.login.error_password);
                return;
            }

            // One-time KDF upgrade for legacy vaults (UUID salt → v2 salt + strong Argon2).
            try {
                const needs = await invoke<boolean>('needs_rekey_migration');
                if (needs) {
                    setStatusMsg(t.login.upgrading_vault);
                    const backupPath = await invoke<string>('migrate_to_v2_keys', { password });
                    toast.success(t.login.upgraded_vault.replace('{path}', backupPath), {
                        duration: 7000,
                    });
                }
            } catch (mErr) {
                console.error('Rekey migration failed', mErr);
                toast.error(t.login.upgrade_failed + ' (' + String(mErr) + ')', { duration: 6000 });
                // Continue — the original vault is untouched and login already succeeded.
            }

            setAuthenticated(true);
            onSuccess();
        } catch (err) {
            const message = String(err);
            if (message.includes('VaultCorrupted')) {
                setVaultCorrupted(true);
                setError('');
            } else {
                setError(message);
            }
        } finally {
            setLoading(false);
            setStatusMsg('');
        }
    };

    // A restore closes the pool and replaces the file underneath it. Letting a
    // login start while that is in flight would hand the restore a pool to close
    // and leave the UI believing it is unlocked, so the two are made mutually
    // exclusive here rather than relying on the modal covering the button.
    const canSubmit =
        !loading &&
        !showRestore &&
        !restoring &&
        !!password &&
        (!isSetup || (password.length >= 8 && password === confirm));

    const loadRestoreBackups = async () => {
        setRestoreLoading(true);
        setRestoreListError('');
        try {
            const list = await invoke<BackupInfo[]>('list_backups_for_recovery');
            setRestoreBackups(list ?? []);
        } catch (e) {
            // An older build without the recovery command must not take the
            // login screen down with it: report it and stay locked.
            const message = String(e);
            setRestoreBackups([]);
            setRestoreListError(message);
            toast.error(message);
        } finally {
            setRestoreLoading(false);
        }
    };

    const openRestore = () => {
        setShowRestore(true);
        setRestoreTarget(null);
        setRestoreError('');
        setRestoredFile('');
        setRestoreBackups([]);
        setRestoreListError('');
        void loadRestoreBackups();
    };

    const closeRestore = () => {
        if (restoring) return;
        const replacedVault = !!restoredFile;
        setShowRestore(false);
        setRestoreTarget(null);
        setRestoreError('');
        setRestoredFile('');
        // Restoring while the app still believed there was no vault (setup
        // screen) means a vault now exists: the login form is the right screen,
        // not "Create Vault". In login mode onSuccess is a no-op.
        if (replacedVault && isSetup) onSuccess();
    };

    const handleRestore = async () => {
        if (!restoreTarget || restoring) return;
        const filename = restoreTarget.filename;
        setRestoring(true);
        setRestoreError('');
        try {
            await invoke('restore_backup_for_recovery', { filename });
            setRestoredFile(filename);
            setRestoreTarget(null);
            // The vault on disk is a different vault now, so anything typed for
            // the old one is wrong by definition. Never sign in automatically.
            setPassword('');
            setConfirm('');
            setError('');
            setVaultCorrupted(false);
            setStatusMsg('');
            toast.success(t.login.restore_success_toast.replace('{filename}', filename), {
                duration: 6000,
            });
        } catch (e) {
            // The backend locks the vault on both paths, so the login screen is
            // still the correct place to be — just report what went wrong.
            setRestoreError(String(e));
        } finally {
            setRestoring(false);
        }
    };

    const unrestorableHint = (kind: BackupInfo['kind']) =>
        kind === 'pre_sqlcipher'
            ? t.login.restore_unrestorable_pre_sqlcipher
            : t.login.restore_unrestorable_generic;

    return (
        <div
            data-tauri-drag-region
            className="relative flex min-h-screen w-full flex-col items-center justify-center bg-background"
        >
            <div data-tauri-drag-region className="absolute inset-0 z-0" />

            <main className="relative z-10 w-full max-w-[320px] flex flex-col items-center">
                <div className="mb-12 flex flex-col items-center">
                    <div className="h-14 w-14 rounded-xl bg-foreground flex items-center justify-center mb-6 relative">
                        <div className="absolute h-2 w-2 rounded-full bg-background top-3.5 left-3.5" />
                        <div className="absolute h-2 w-2 rounded-full bg-background top-3.5 right-3.5 opacity-70" />
                        <div className="absolute h-6 w-2 rounded-full bg-background bottom-3" />
                    </div>
                    <h1 className="text-[19px] font-semibold tracking-tight text-foreground">
                        {isSetup ? t.login.title_setup : t.login.title_login}
                    </h1>
                    <p className="text-[13px] text-muted-foreground mt-1.5">
                        {isSetup ? t.login.subtitle_setup : t.login.subtitle_login}
                    </p>
                </div>

                <form onSubmit={handleSubmit} className="w-full">
                    <div className="relative">
                        <Input
                            type={showPassword ? 'text' : 'password'}
                            placeholder={
                                isSetup ? t.login.placeholder_setup : t.login.placeholder_login
                            }
                            value={password}
                            onChange={(e) => setPassword(e.target.value)}
                            disabled={loading}
                            className={cn('h-10 pr-20', capsLock && 'pr-28')}
                            autoFocus
                        />
                        {capsLock && (
                            <span
                                className="absolute right-20 top-1/2 -translate-y-1/2 inline-flex items-center gap-0.5 rounded bg-yellow-500/15 text-yellow-600 dark:text-yellow-500 text-[10px] font-medium px-1.5 py-0.5"
                                title={t.login.caps_lock_on}
                            >
                                <ArrowBigUp className="h-3 w-3" />
                            </span>
                        )}
                        <Button
                            type="button"
                            size="icon"
                            variant="ghost"
                            className="absolute right-10 top-0.5 h-9 w-9 rounded-md text-muted-foreground hover:text-foreground"
                            onClick={() => setShowPassword((s) => !s)}
                            tabIndex={-1}
                            title={showPassword ? t.login.hide_password : t.login.show_password}
                        >
                            {showPassword ? (
                                <EyeOff className="h-3.5 w-3.5" />
                            ) : (
                                <Eye className="h-3.5 w-3.5" />
                            )}
                        </Button>
                        <Button
                            size="icon"
                            type="submit"
                            variant="ghost"
                            className="absolute right-0.5 top-0.5 h-9 w-9 rounded-md text-muted-foreground hover:text-foreground"
                            disabled={!canSubmit}
                        >
                            {loading ? (
                                <div className="h-3.5 w-3.5 animate-spin rounded-full border-[1.5px] border-foreground border-t-transparent" />
                            ) : (
                                <ArrowRight className="h-3.5 w-3.5" />
                            )}
                        </Button>
                    </div>

                    {isSetup && password.length > 0 && (
                        <div className="mt-2">
                            <div className="flex gap-0.5 h-0.5 rounded-full overflow-hidden">
                                {[0, 1, 2, 3].map((level) => {
                                    let color = 'bg-border';
                                    if (strength === 0)
                                        color = level === 0 ? 'bg-red-500' : 'bg-border';
                                    if (strength === 1)
                                        color = level <= 1 ? 'bg-yellow-500' : 'bg-border';
                                    if (strength === 2)
                                        color = level <= 2 ? 'bg-blue-500' : 'bg-border';
                                    if (strength === 3) color = 'bg-green-500';
                                    return (
                                        <div
                                            key={level}
                                            className={cn('flex-1 transition-colors', color)}
                                        />
                                    );
                                })}
                            </div>
                            <div className="text-[11px] text-muted-foreground mt-1.5 text-right">
                                {strengthLabels[strength]}
                            </div>
                        </div>
                    )}

                    {isSetup && (
                        <div className="relative mt-2">
                            <Input
                                type={showPassword ? 'text' : 'password'}
                                placeholder={t.login.placeholder_setup_confirm}
                                value={confirm}
                                onChange={(e) => setConfirm(e.target.value)}
                                disabled={loading}
                                className={cn('h-10', capsLock && 'pr-10')}
                            />
                            {capsLock && (
                                <span
                                    className="absolute right-2 top-1/2 -translate-y-1/2 inline-flex items-center gap-0.5 rounded bg-yellow-500/15 text-yellow-600 dark:text-yellow-500 text-[10px] font-medium px-1.5 py-0.5"
                                    title={t.login.caps_lock_on}
                                >
                                    <ArrowBigUp className="h-3 w-3" />
                                </span>
                            )}
                        </div>
                    )}

                    {statusMsg && (
                        <div className="mt-3 text-[12px] text-muted-foreground text-center">
                            {statusMsg}
                        </div>
                    )}

                    {error && (
                        <div className="mt-3 text-[13px] text-destructive text-center">{error}</div>
                    )}

                    {vaultCorrupted && (
                        <div className="mt-3 rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2.5 text-left">
                            <p className="text-[12.5px] font-medium text-destructive">
                                {t.login.error_vault_corrupted}
                            </p>
                            <p className="mt-1 text-[11.5px] leading-relaxed text-muted-foreground">
                                {t.login.error_vault_corrupted_hint}
                            </p>
                        </div>
                    )}
                </form>

                <button
                    type="button"
                    className="mt-5 inline-flex items-center gap-1.5 text-[11.5px] text-muted-foreground/70 hover:text-foreground transition-colors disabled:opacity-40 disabled:pointer-events-none"
                    onClick={openRestore}
                    disabled={loading}
                >
                    <ArchiveRestore className="h-3 w-3" />
                    {t.login.restore_link}
                </button>
            </main>

            <footer className="absolute bottom-6 w-full text-center z-10">
                <p className="text-[11px] text-muted-foreground/60 tracking-wide">
                    {t.login.footer}
                </p>
            </footer>

            <UpdateTriggerButton variant="login" className="fixed bottom-4 right-4 z-10" />

            {showRestore && (
                <div
                    className="fixed inset-0 z-50 bg-background/80 flex items-center justify-center p-4"
                    onClick={() => !restoring && closeRestore()}
                >
                    <div
                        className="bg-card border border-border rounded-lg w-full max-w-lg flex flex-col max-h-[80vh]"
                        onClick={(e) => e.stopPropagation()}
                    >
                        <div className="flex items-start justify-between gap-3 px-5 py-4 border-b border-border shrink-0">
                            <div className="min-w-0">
                                <h3 className="text-[14px] font-semibold">
                                    {t.login.restore_title}
                                </h3>
                                <p className="text-[11.5px] text-muted-foreground mt-0.5">
                                    {t.login.restore_subtitle}
                                </p>
                            </div>
                            <Button
                                variant="ghost"
                                size="icon"
                                className="h-7 w-7 text-muted-foreground shrink-0"
                                onClick={closeRestore}
                                disabled={restoring}
                            >
                                <X className="h-3.5 w-3.5" />
                            </Button>
                        </div>

                        <div className="flex-1 overflow-y-auto px-5 py-4">
                            {restoredFile ? (
                                <div className="flex items-start gap-3">
                                    <div className="h-8 w-8 rounded-full bg-green-500/10 flex items-center justify-center shrink-0 mt-0.5">
                                        <Check className="h-4 w-4 text-green-600 dark:text-green-500" />
                                    </div>
                                    <div className="min-w-0">
                                        <h4 className="text-[13.5px] font-medium">
                                            {t.login.restore_done_title}
                                        </h4>
                                        <p className="text-[12px] text-muted-foreground mt-1.5 leading-relaxed">
                                            {t.login.restore_done_message.replace(
                                                '{filename}',
                                                restoredFile
                                            )}
                                        </p>
                                        <p className="text-[11.5px] text-muted-foreground/80 mt-2 leading-relaxed">
                                            {t.login.restore_done_note}
                                        </p>
                                    </div>
                                </div>
                            ) : restoreTarget ? (
                                <div>
                                    <div className="flex items-start gap-3">
                                        <div className="h-8 w-8 rounded-full bg-destructive/10 flex items-center justify-center shrink-0 mt-0.5">
                                            <AlertTriangle className="h-4 w-4 text-destructive" />
                                        </div>
                                        <div className="min-w-0">
                                            <h4 className="text-[13.5px] font-semibold">
                                                {t.login.restore_confirm_title}
                                            </h4>
                                            <p className="text-[12.5px] text-muted-foreground mt-1.5 leading-relaxed">
                                                {t.login.restore_confirm_message.replace(
                                                    '{filename}',
                                                    restoreTarget.filename
                                                )}
                                            </p>
                                            <p className="text-[12px] text-destructive/90 mt-2 leading-relaxed">
                                                {t.login.restore_confirm_warning}
                                            </p>
                                        </div>
                                    </div>
                                    {restoreError && (
                                        <div className="mt-3 rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2">
                                            <p className="text-[12px] text-destructive break-words">
                                                {restoreError}
                                            </p>
                                            <p className="text-[11.5px] text-muted-foreground mt-1 leading-relaxed">
                                                {t.login.restore_failed_hint}
                                            </p>
                                        </div>
                                    )}
                                </div>
                            ) : restoreLoading ? (
                                <div className="flex items-center justify-center py-8 text-muted-foreground">
                                    <Loader2 className="h-4 w-4 animate-spin mr-2" />
                                    <span className="text-[12.5px]">{t.login.restore_loading}</span>
                                </div>
                            ) : restoreListError ? (
                                <div>
                                    <div className="rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2.5">
                                        <p className="text-[12px] font-medium text-destructive">
                                            {t.login.restore_list_failed}
                                        </p>
                                        <p className="text-[11.5px] text-muted-foreground mt-1 break-words font-mono">
                                            {restoreListError}
                                        </p>
                                    </div>
                                    <div className="flex justify-center mt-3">
                                        <Button
                                            variant="outline"
                                            size="sm"
                                            className="h-7 px-3 text-[12px]"
                                            onClick={loadRestoreBackups}
                                        >
                                            <RotateCw className="h-3 w-3 mr-1.5" />
                                            {t.common.retry}
                                        </Button>
                                    </div>
                                </div>
                            ) : restoreBackups.length === 0 ? (
                                <div className="py-8 text-center">
                                    <p className="text-[12.5px] text-muted-foreground">
                                        {t.login.restore_empty}
                                    </p>
                                    <p className="text-[11.5px] text-muted-foreground/70 mt-1">
                                        {t.login.restore_empty_hint}
                                    </p>
                                </div>
                            ) : (
                                <div className="space-y-1.5">
                                    {restoreBackups.map((backup) => {
                                        const restorable = isBackupRestorable(backup);
                                        const kindLabel = backupKindLabel(backup.kind, t);
                                        return (
                                            <div
                                                key={backup.filename}
                                                className="border border-border rounded-md px-3 py-2.5"
                                            >
                                                <div className="flex items-center gap-1.5 min-w-0">
                                                    <div className="text-[12px] font-mono truncate text-foreground">
                                                        {backup.filename}
                                                    </div>
                                                    {kindLabel && (
                                                        <span className="text-[10px] text-muted-foreground bg-muted rounded px-1.5 py-0.5 shrink-0 whitespace-nowrap">
                                                            {kindLabel}
                                                        </span>
                                                    )}
                                                </div>
                                                <div className="text-[11px] text-muted-foreground mt-0.5">
                                                    {backup.modified} ·{' '}
                                                    {formatBackupSize(backup.size)}
                                                </div>
                                                {!restorable && (
                                                    <p className="text-[11.5px] text-destructive/90 mt-1.5 leading-relaxed">
                                                        {unrestorableHint(backup.kind)}
                                                    </p>
                                                )}
                                                <div className="flex justify-end mt-1.5">
                                                    <Button
                                                        variant="outline"
                                                        size="sm"
                                                        className="h-6 px-2.5 text-[11.5px]"
                                                        disabled={!restorable}
                                                        onClick={() => {
                                                            setRestoreError('');
                                                            setRestoreTarget(backup);
                                                        }}
                                                    >
                                                        {t.login.restore_action}
                                                    </Button>
                                                </div>
                                            </div>
                                        );
                                    })}
                                </div>
                            )}
                        </div>

                        <div className="flex items-center justify-end gap-1.5 px-5 py-3 border-t border-border shrink-0">
                            {restoredFile ? (
                                <Button size="sm" onClick={closeRestore}>
                                    {t.login.restore_done_action}
                                </Button>
                            ) : restoreTarget ? (
                                <>
                                    <Button
                                        variant="ghost"
                                        size="sm"
                                        disabled={restoring}
                                        onClick={() => {
                                            setRestoreTarget(null);
                                            setRestoreError('');
                                        }}
                                    >
                                        {t.common.back}
                                    </Button>
                                    <Button
                                        variant="destructive"
                                        size="sm"
                                        disabled={restoring}
                                        onClick={handleRestore}
                                    >
                                        {restoring ? (
                                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                        ) : (
                                            <>
                                                <AlertTriangle className="h-3.5 w-3.5 mr-1.5" />
                                                {t.login.restore_confirm_action}
                                            </>
                                        )}
                                    </Button>
                                </>
                            ) : (
                                <Button
                                    variant="ghost"
                                    size="sm"
                                    onClick={closeRestore}
                                    disabled={restoring}
                                >
                                    {t.common.cancel}
                                </Button>
                            )}
                        </div>
                    </div>
                </div>
            )}
        </div>
    );
}
