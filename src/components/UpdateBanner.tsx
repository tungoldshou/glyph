import { useEffect } from 'react';
import { createPortal } from 'react-dom';
import { Button } from '@/components/ui/button';
import { AlertTriangle, ArrowUpCircle, Download, Loader2, X } from 'lucide-react';
import { useAppStore } from '@/store';
import { translations } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import { useUpdater } from '@/hooks/useUpdater';

export interface UpdateTriggerButtonProps {
    variant?: 'sidebar' | 'login';
    className?: string;
}

export function UpdateTriggerButton({ variant = 'sidebar', className }: UpdateTriggerButtonProps) {
    const language = useAppStore((state) => state.language);
    const { status, availableVersion, progress, openUpdateModal } = useUpdater();
    const t = translations[language];

    const visible =
        status === 'available' ||
        status === 'downloading' ||
        status === 'installing' ||
        status === 'restarting';

    if (!visible) return null;

    const version = availableVersion ?? '';
    const label = t.sidebar.update_available.replace('{version}', version);
    const busy = status === 'downloading' || status === 'installing' || status === 'restarting';

    if (variant === 'login') {
        return (
            <button
                type="button"
                onClick={openUpdateModal}
                title={label}
                className={cn(
                    'inline-flex h-7 items-center gap-1.5 rounded-full border border-brand/25 bg-brand-soft px-3 text-[12px] font-medium text-brand transition-colors hover:bg-brand-soft/70',
                    className
                )}
            >
                {busy ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                    <ArrowUpCircle className="h-3.5 w-3.5" />
                )}
                <span>{label}</span>
            </button>
        );
    }

    return (
        <button
            type="button"
            onClick={openUpdateModal}
            title={label}
            className={cn(
                'flex h-7 w-full items-center justify-between gap-2 rounded-md bg-brand-soft px-2 text-[13px] font-medium text-brand transition-colors hover:bg-brand-soft/80',
                className
            )}
        >
            <span className="flex min-w-0 items-center gap-2">
                {status === 'available' ? (
                    <ArrowUpCircle className="h-3.5 w-3.5 shrink-0" />
                ) : status === 'downloading' ? (
                    <Download className="h-3.5 w-3.5 shrink-0" />
                ) : (
                    <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />
                )}
                <span className="truncate">{label}</span>
            </span>
            {status === 'available' && (
                <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-brand" />
            )}
            {status === 'downloading' && (
                <span className="shrink-0 font-mono text-[11px] tabular-nums">{progress}%</span>
            )}
        </button>
    );
}

export function UpdateModal() {
    const language = useAppStore((state) => state.language);
    const t = translations[language];
    const {
        status,
        currentVersion,
        availableVersion,
        releaseNotes,
        progress,
        error,
        isModalOpen,
        installUpdate,
        dismissModal,
    } = useUpdater();

    const isInstalling = status === 'installing' || status === 'restarting';
    const isBusy = status === 'downloading' || isInstalling;
    const canInstall = status === 'available' || status === 'error';

    useEffect(() => {
        if (!isModalOpen || isInstalling) return;
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
                dismissModal();
            }
        };
        window.addEventListener('keydown', onKeyDown);
        return () => window.removeEventListener('keydown', onKeyDown);
    }, [isModalOpen, isInstalling, dismissModal]);

    if (!isModalOpen || !availableVersion) return null;

    const handleDismiss = () => {
        if (isInstalling) return;
        dismissModal();
    };

    const statusText =
        status === 'downloading'
            ? t.updater.downloading.replace('{percent}', String(progress))
            : status === 'installing'
              ? t.updater.installing
              : status === 'restarting'
                ? t.updater.restarting
                : null;

    const versionText = t.updater.version_transition
        .replace('{current}', currentVersion || '…')
        .replace('{latest}', availableVersion);

    return createPortal(
        <div
            className="fixed inset-0 z-50 flex items-center justify-center bg-background/80 p-4"
            onClick={handleDismiss}
        >
            <div
                role="dialog"
                aria-modal="true"
                aria-labelledby="glyph-update-title"
                className="flex max-h-[82vh] w-full max-w-md flex-col overflow-hidden rounded-lg border border-border bg-card shadow-xl"
                onClick={(e) => e.stopPropagation()}
            >
                <div className="flex shrink-0 items-start justify-between gap-3 border-b border-border px-5 py-4">
                    <div className="min-w-0">
                        <h3 id="glyph-update-title" className="text-[14px] font-semibold">
                            {t.updater.modal_title}
                        </h3>
                        <span className="mt-1 inline-flex items-center rounded bg-brand-soft px-2 py-0.5 font-mono text-[11px] font-medium text-brand">
                            {versionText}
                        </span>
                    </div>
                    <Button
                        variant="ghost"
                        size="icon"
                        className="h-7 w-7 shrink-0 text-muted-foreground hover:text-foreground"
                        onClick={handleDismiss}
                        disabled={isInstalling}
                        aria-label={t.common.close}
                    >
                        <X className="h-3.5 w-3.5" />
                    </Button>
                </div>

                <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
                    <div>
                        <div className="mb-1.5 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                            {t.updater.release_notes}
                        </div>
                        <div
                            className={cn(
                                'max-h-56 overflow-y-auto whitespace-pre-wrap rounded-md border border-border bg-panel p-3 text-[12.5px] leading-relaxed',
                                releaseNotes ? 'text-foreground/90' : 'italic text-muted-foreground'
                            )}
                        >
                            {releaseNotes || t.updater.no_release_notes}
                        </div>
                    </div>

                    {statusText && (
                        <div className="space-y-2">
                            <div className="flex items-center gap-2 text-[12px] text-muted-foreground">
                                <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-brand" />
                                <span>{statusText}</span>
                            </div>
                            <div className="h-1.5 overflow-hidden rounded-full bg-accent">
                                <div
                                    className="h-full rounded-full bg-brand transition-all duration-300"
                                    style={{
                                        width: `${
                                            status === 'downloading'
                                                ? Math.max(0, Math.min(100, progress))
                                                : 100
                                        }%`,
                                    }}
                                />
                            </div>
                        </div>
                    )}

                    {status === 'error' && (
                        <div className="flex items-start gap-2 rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2.5 text-[12px] text-destructive">
                            <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                            <span className="break-words leading-relaxed">
                                {t.updater.error_install.replace(
                                    '{error}',
                                    error || t.common.error
                                )}
                            </span>
                        </div>
                    )}
                </div>

                <div className="flex shrink-0 items-center justify-end gap-1.5 border-t border-border px-5 py-3">
                    <Button
                        variant="ghost"
                        size="sm"
                        onClick={handleDismiss}
                        disabled={isInstalling}
                    >
                        {t.updater.action_later}
                    </Button>
                    <Button
                        size="sm"
                        onClick={() => void installUpdate()}
                        disabled={isBusy || !canInstall}
                    >
                        {isBusy ? (
                            <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                        ) : (
                            <Download className="mr-1.5 h-3.5 w-3.5" />
                        )}
                        {t.updater.action_install}
                    </Button>
                </div>
            </div>
        </div>,
        document.body
    );
}
