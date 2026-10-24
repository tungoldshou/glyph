import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '../store';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { ArrowRight, Eye, EyeOff, ArrowBigUp } from 'lucide-react';
import { translations } from '@/lib/i18n';
import { toast } from 'sonner';
import { checkPasswordStrength } from '@/lib/password';
import { cn } from '@/lib/utils';
import { useCapsLock } from '@/hooks/useCapsLock';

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

    const canSubmit =
        !loading && !!password && (!isSetup || (password.length >= 8 && password === confirm));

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
            </main>

            <footer className="absolute bottom-6 w-full text-center z-10">
                <p className="text-[11px] text-muted-foreground/60 tracking-wide">
                    {t.login.footer}
                </p>
            </footer>
        </div>
    );
}
