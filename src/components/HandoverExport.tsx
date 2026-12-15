import { Fragment, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import {
    AlertCircle,
    AlertTriangle,
    ArrowLeft,
    ArrowRight,
    Check,
    CheckCircle2,
    Copy,
    Database,
    Download,
    Eye,
    EyeOff,
    FileLock2,
    FileText,
    HelpCircle,
    Inbox,
    KeyRound,
    Loader2,
    Lock,
    Search,
    Server,
    ShieldCheck,
    Smartphone,
    StickyNote,
    Table2,
    Tag,
    Wand2,
    X,
    type LucideIcon,
} from 'lucide-react';
import { toast } from 'sonner';
import { useAppStore, type VaultEntry } from '@/store';
import { translations } from '@/lib/i18n';
import { formatOpsSubtitle, normalizeTags } from '@/lib/ops';
import { checkPasswordStrength, generatePassword } from '@/lib/password';
import { copyToClipboardSafely } from '@/lib/clipboard';
import { cn } from '@/lib/utils';
import { entryProjectId, type Project } from '@/lib/projects';

export interface HandoverExportProps {
    entries: VaultEntry[];
    projects?: Project[];
    initialSelectedIds?: string[];
    onClose: () => void;
}

type HandoverFormat = 'encrypted_html' | 'markdown' | 'csv';

interface ExportResult {
    exportedCount: number;
    path: string;
    format: string;
}

const CATEGORY_META = [
    { id: 'login', icon: Lock, labelKey: 'cat_login' },
    { id: 'server', icon: Server, labelKey: 'cat_server' },
    { id: 'database', icon: Database, labelKey: 'cat_database' },
    { id: 'secure_note', icon: StickyNote, labelKey: 'cat_secure_note' },
    { id: 'other', icon: HelpCircle, labelKey: 'cat_other' },
] as const;

type CategoryId = (typeof CATEGORY_META)[number]['id'];

const FORMAT_META: Record<
    HandoverFormat,
    { icon: LucideIcon; extension: string; filterName: string }
> = {
    encrypted_html: { icon: FileLock2, extension: 'html', filterName: 'HTML' },
    markdown: { icon: FileText, extension: 'md', filterName: 'Markdown' },
    csv: { icon: Table2, extension: 'csv', filterName: 'CSV' },
};

function normalizeCategoryId(category?: string | null): CategoryId {
    const id = (category ?? '').trim().toLowerCase();
    if (!id) return 'login';
    return CATEGORY_META.some((item) => item.id === id) ? (id as CategoryId) : 'other';
}

function todayStamp(): string {
    const now = new Date();
    const month = String(now.getMonth() + 1).padStart(2, '0');
    const day = String(now.getDate()).padStart(2, '0');
    return `${now.getFullYear()}-${month}-${day}`;
}

function isMasterPasswordError(raw: string): boolean {
    const message = raw.toLowerCase();
    const mentionsMaster = message.includes('master') && message.includes('password');
    if (mentionsMaster) {
        return (
            message.includes('incorrect') ||
            message.includes('invalid') ||
            message.includes('wrong') ||
            message.includes('mismatch') ||
            message.includes('fail')
        );
    }
    return (
        message.includes('incorrect password') ||
        message.includes('invalid password') ||
        message.includes('wrong password')
    );
}

export function HandoverExport({
    entries,
    projects = [],
    initialSelectedIds,
    onClose,
}: HandoverExportProps) {
    const language = useAppStore((state) => state.language);
    const clipboardClearDuration = useAppStore((state) => state.clipboardClearDuration);
    const t = translations[language];

    const [step, setStep] = useState<0 | 1 | 2>(0);
    const [selectedProjects, setSelectedProjects] = useState<Set<string>>(() => new Set());
    const [selectedCategories, setSelectedCategories] = useState<Set<CategoryId>>(() => new Set());
    const [selectedTags, setSelectedTags] = useState<Set<string>>(() => new Set());
    const [searchQuery, setSearchQuery] = useState('');
    const [selectedIds, setSelectedIds] = useState<Set<string>>(
        () => new Set(initialSelectedIds ?? [])
    );

    const [format, setFormat] = useState<HandoverFormat>('encrypted_html');
    const [includeSshKey, setIncludeSshKey] = useState(true);
    const [includeTotp, setIncludeTotp] = useState(true);
    const [includeNotes, setIncludeNotes] = useState(true);
    const [passphrase, setPassphrase] = useState('');
    const [confirmPassphrase, setConfirmPassphrase] = useState('');
    const [showPassphrase, setShowPassphrase] = useState(false);
    const [masterPassword, setMasterPassword] = useState('');
    const [showMasterPassword, setShowMasterPassword] = useState(false);
    const [exporting, setExporting] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [result, setResult] = useState<ExportResult | null>(null);

    const projectLabel = (projectId: string) =>
        projects.find((project) => project.id === projectId)?.name.trim() ||
        (projectId === 'default'
            ? t.sidebar.default_project
            : projects.find((project) => project.id === projectId)?.id || '');

    const toggleProject = (projectId: string) => {
        setSelectedProjects((prev) => {
            const next = new Set(prev);
            if (next.has(projectId)) next.delete(projectId);
            else next.add(projectId);
            return next;
        });
    };

    const allTags = useMemo(() => {
        const collected = normalizeTags(entries.flatMap((entry) => entry.tags ?? []));
        return collected.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
    }, [entries]);

    const matchedEntries = useMemo(() => {
        const terms = searchQuery.trim().toLowerCase().split(/\s+/).filter(Boolean);

        return entries
            .filter((entry) => {
                if (selectedProjects.size > 0 && !selectedProjects.has(entryProjectId(entry))) {
                    return false;
                }

                const category = normalizeCategoryId(entry.category);
                if (selectedCategories.size > 0 && !selectedCategories.has(category)) {
                    return false;
                }

                const tags = normalizeTags(entry.tags ?? []);
                if (selectedTags.size > 0 && !tags.some((tag) => selectedTags.has(tag))) {
                    return false;
                }

                if (terms.length > 0) {
                    const haystack = [
                        entry.title,
                        entry.username ?? '',
                        entry.host ?? '',
                        entry.db_name ?? '',
                        entry.url ?? '',
                        projectLabel(entryProjectId(entry)),
                        ...tags,
                    ]
                        .join('\n')
                        .toLowerCase();
                    if (!terms.every((term) => haystack.includes(term))) return false;
                }

                return true;
            })
            .sort((a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base' }));
    }, [
        entries,
        projects,
        searchQuery,
        selectedProjects,
        selectedCategories,
        selectedTags,
        language,
    ]);

    const toggleCategory = (id: CategoryId) => {
        setSelectedCategories((prev) => {
            const next = new Set(prev);
            if (next.has(id)) next.delete(id);
            else next.add(id);
            return next;
        });
    };

    const toggleTag = (tag: string) => {
        setSelectedTags((prev) => {
            const next = new Set(prev);
            if (next.has(tag)) next.delete(tag);
            else next.add(tag);
            return next;
        });
    };

    const toggleEntry = (id: string) => {
        setSelectedIds((prev) => {
            const next = new Set(prev);
            if (next.has(id)) next.delete(id);
            else next.add(id);
            return next;
        });
    };

    const selectMatched = () => {
        setSelectedIds((prev) => {
            const next = new Set(prev);
            matchedEntries.forEach((entry) => next.add(entry.id));
            return next;
        });
    };

    const clearSelection = () => setSelectedIds(new Set());

    const clearSecrets = () => {
        setPassphrase('');
        setConfirmPassphrase('');
        setMasterPassword('');
        setShowPassphrase(false);
        setShowMasterPassword(false);
    };

    const handleClose = () => {
        clearSecrets();
        onClose();
    };

    const handleBack = () => {
        if (exporting) return;
        if (step === 1) {
            setError(null);
            setStep(0);
            return;
        }
        handleClose();
    };

    const generateHandoverPassphrase = () => {
        const generated = generatePassword({
            length: 16,
            uppercase: true,
            lowercase: true,
            numbers: true,
            symbols: false,
        });
        setPassphrase(generated);
        setConfirmPassphrase(generated);
        setShowPassphrase(true);
        setError(null);
    };

    const handleExport = async () => {
        if (exporting) return;

        if (format === 'encrypted_html') {
            if (passphrase.length < 8) {
                setError(t.handover.passphrase_too_short);
                return;
            }
            if (passphrase !== confirmPassphrase) {
                setError(t.handover.passphrase_mismatch);
                return;
            }
        } else if (!masterPassword) {
            setError(t.handover.master_verify_required);
            return;
        }

        const meta = FORMAT_META[format];
        setError(null);
        setExporting(true);

        try {
            const filePath = await save({
                defaultPath: `glyph-handover-${todayStamp()}.${meta.extension}`,
                filters: [{ name: meta.filterName, extensions: [meta.extension] }],
            });
            if (!filePath) return;

            const res = await invoke<{ exportedCount: number; path: string; format: string }>(
                'export_handover',
                {
                    payload: {
                        entryIds: Array.from(selectedIds),
                        path: filePath,
                        format,
                        includeSshKey,
                        includeTotp,
                        includeNotes,
                        masterPassword: format === 'encrypted_html' ? null : masterPassword,
                        handoverPassphrase: format === 'encrypted_html' ? passphrase : null,
                    },
                }
            );

            setMasterPassword('');
            setShowMasterPassword(false);
            setConfirmPassphrase('');
            if (format !== 'encrypted_html') {
                setPassphrase('');
            }
            setShowPassphrase(false);
            setResult({
                exportedCount: res.exportedCount,
                path: res.path || filePath,
                format: res.format || format,
            });
            setError(null);
            setStep(2);
        } catch (err) {
            const message = err instanceof Error ? err.message : String(err);
            if (format !== 'encrypted_html' && isMasterPasswordError(message)) {
                setError(t.handover.master_verify_invalid);
            } else {
                setError(message || t.common.error);
            }
        } finally {
            setExporting(false);
        }
    };

    const copyPassphrase = async () => {
        if (!passphrase) return;
        try {
            await copyToClipboardSafely(passphrase, clipboardClearDuration);
            toast.success(t.handover.done_passphrase_copied, { duration: 1800 });
        } catch {
            toast.error(t.detail.toast_copy_failed);
        }
    };

    const stepLabels = [t.handover.step_select, t.handover.step_options, t.handover.step_done];
    const passwordStrength = checkPasswordStrength(passphrase);
    const strengthLabels = [
        t.login.strength_weak,
        t.login.strength_fair,
        t.login.strength_good,
        t.login.strength_strong,
    ];
    const strengthColors = [
        'text-red-500',
        'text-yellow-600 dark:text-yellow-500',
        'text-blue-500',
        'text-green-500',
    ];

    const strengthBarColor = (level: number) => {
        if (passphrase.length === 0) return 'bg-border';
        if (passwordStrength === 0) return level === 0 ? 'bg-red-500' : 'bg-border';
        if (passwordStrength === 1) return level <= 1 ? 'bg-yellow-500' : 'bg-border';
        if (passwordStrength === 2) return level <= 2 ? 'bg-blue-500' : 'bg-border';
        return 'bg-green-500';
    };

    const formatOptions: {
        id: HandoverFormat;
        icon: LucideIcon;
        title: string;
        description: string;
    }[] = [
        {
            id: 'encrypted_html',
            icon: FORMAT_META.encrypted_html.icon,
            title: t.handover.format_encrypted_html,
            description: t.handover.format_encrypted_html_desc,
        },
        {
            id: 'markdown',
            icon: FORMAT_META.markdown.icon,
            title: t.handover.format_markdown,
            description: t.handover.format_markdown_desc,
        },
        {
            id: 'csv',
            icon: FORMAT_META.csv.icon,
            title: t.handover.format_csv,
            description: t.handover.format_csv_desc,
        },
    ];

    const sensitiveOptions = [
        {
            key: 'ssh',
            icon: KeyRound,
            label: t.handover.include_ssh_key,
            checked: includeSshKey,
            onChange: setIncludeSshKey,
        },
        {
            key: 'totp',
            icon: Smartphone,
            label: t.handover.include_totp,
            checked: includeTotp,
            onChange: setIncludeTotp,
        },
        {
            key: 'notes',
            icon: StickyNote,
            label: t.handover.include_notes,
            checked: includeNotes,
            onChange: setIncludeNotes,
        },
    ];

    return (
        <div className="flex h-full min-h-0 flex-col">
            <div className="mb-4 flex shrink-0 items-start justify-between gap-4">
                <div className="flex min-w-0 items-start gap-2.5">
                    <Button
                        variant="ghost"
                        size="icon"
                        onClick={handleBack}
                        disabled={exporting}
                        className="-ml-1 h-7 w-7 shrink-0 text-muted-foreground hover:text-foreground"
                        aria-label={step === 1 ? t.handover.prev_step : t.common.close}
                    >
                        <ArrowLeft className="h-4 w-4" />
                    </Button>
                    <div className="min-w-0">
                        <h2 className="text-[20px] font-semibold tracking-tight">
                            {t.handover.title}
                        </h2>
                        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
                            {t.handover.subtitle}
                        </p>
                    </div>
                </div>
                <Button
                    variant="ghost"
                    size="icon"
                    onClick={handleClose}
                    disabled={exporting}
                    className="h-7 w-7 shrink-0 text-muted-foreground hover:text-foreground"
                    aria-label={t.common.close}
                >
                    <X className="h-3.5 w-3.5" />
                </Button>
            </div>

            <div className="mb-5 flex shrink-0 items-center gap-2 select-none">
                {stepLabels.map((label, index) => {
                    const isActive = step === index;
                    const isDone = index < step;
                    return (
                        <Fragment key={label}>
                            {index > 0 && (
                                <div
                                    className={cn(
                                        'h-px flex-1',
                                        index <= step ? 'bg-brand/40' : 'bg-border'
                                    )}
                                />
                            )}
                            <div
                                className={cn(
                                    'flex items-center gap-1 whitespace-nowrap text-[11.5px]',
                                    isActive
                                        ? 'font-medium text-foreground'
                                        : isDone
                                          ? 'text-brand'
                                          : 'text-muted-foreground/70'
                                )}
                            >
                                {isDone && <Check className="h-3 w-3" />}
                                {label}
                            </div>
                        </Fragment>
                    );
                })}
            </div>

            {step === 0 && (
                <div className="flex min-h-0 flex-1 flex-col gap-3">
                    <div className="shrink-0 space-y-2.5">
                        {projects.length > 0 && (
                            <div>
                                <div className="mb-1.5 text-[10.5px] font-medium uppercase tracking-wider text-muted-foreground/60">
                                    {t.handover.filter_by_project}
                                </div>
                                <div className="flex flex-wrap gap-1.5">
                                    {projects.map((project) => {
                                        const active = selectedProjects.has(project.id);
                                        const label =
                                            project.name.trim() || t.sidebar.default_project;
                                        return (
                                            <button
                                                key={project.id}
                                                type="button"
                                                onClick={() => toggleProject(project.id)}
                                                aria-pressed={active}
                                                className={cn(
                                                    'inline-flex h-7 items-center gap-1.5 rounded-md border px-2.5 text-[12px] transition-colors',
                                                    active
                                                        ? 'border-brand/30 bg-brand-soft font-medium text-brand'
                                                        : 'border-border text-muted-foreground hover:bg-accent/60 hover:text-foreground'
                                                )}
                                            >
                                                {label}
                                            </button>
                                        );
                                    })}
                                </div>
                            </div>
                        )}

                        <div>
                            <div className="mb-1.5 text-[10.5px] font-medium uppercase tracking-wider text-muted-foreground/60">
                                {t.handover.filter_by_category}
                            </div>
                            <div className="flex flex-wrap gap-1.5">
                                {CATEGORY_META.map((cat) => {
                                    const Icon = cat.icon;
                                    const active = selectedCategories.has(cat.id);
                                    return (
                                        <button
                                            key={cat.id}
                                            type="button"
                                            onClick={() => toggleCategory(cat.id)}
                                            aria-pressed={active}
                                            className={cn(
                                                'inline-flex h-7 items-center gap-1.5 rounded-md border px-2.5 text-[12px] transition-colors',
                                                active
                                                    ? 'border-brand/30 bg-brand-soft font-medium text-brand'
                                                    : 'border-border text-muted-foreground hover:bg-accent/60 hover:text-foreground'
                                            )}
                                        >
                                            <Icon className="h-3 w-3 shrink-0" />
                                            {t.create[cat.labelKey]}
                                        </button>
                                    );
                                })}
                            </div>
                        </div>

                        {allTags.length > 0 && (
                            <div>
                                <div className="mb-1.5 text-[10.5px] font-medium uppercase tracking-wider text-muted-foreground/60">
                                    {t.handover.filter_by_tags}
                                </div>
                                <div className="flex flex-wrap gap-1.5">
                                    {allTags.map((tag) => {
                                        const active = selectedTags.has(tag);
                                        return (
                                            <button
                                                key={tag}
                                                type="button"
                                                onClick={() => toggleTag(tag)}
                                                aria-pressed={active}
                                                className={cn(
                                                    'inline-flex h-7 items-center gap-1 rounded-md border px-2.5 text-[12px] transition-colors',
                                                    active
                                                        ? 'border-brand/30 bg-brand-soft font-medium text-brand'
                                                        : 'border-border text-muted-foreground hover:bg-accent/60 hover:text-foreground'
                                                )}
                                            >
                                                <Tag className="h-3 w-3 shrink-0" />
                                                {tag}
                                            </button>
                                        );
                                    })}
                                </div>
                            </div>
                        )}

                        <div className="relative">
                            <Search className="absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground/60" />
                            <Input
                                value={searchQuery}
                                onChange={(e) => setSearchQuery(e.target.value)}
                                placeholder={t.handover.search_entries}
                                className="h-8 border-transparent bg-muted/60 pl-8 pr-8 text-[13px] focus-visible:border-border focus-visible:bg-background"
                            />
                            {searchQuery && (
                                <button
                                    type="button"
                                    onClick={() => setSearchQuery('')}
                                    className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-0.5 text-muted-foreground/60 transition-colors hover:text-foreground"
                                    aria-label={t.common.close}
                                >
                                    <X className="h-3 w-3" />
                                </button>
                            )}
                        </div>
                    </div>

                    <div className="flex shrink-0 items-center justify-between gap-3">
                        <span className="text-[11.5px] text-muted-foreground">
                            {t.handover.matched_summary
                                .replace('{selected}', String(selectedIds.size))
                                .replace('{total}', String(entries.length))}
                        </span>
                        <div className="flex items-center gap-1">
                            <Button
                                type="button"
                                variant="ghost"
                                size="sm"
                                className="h-7 px-2 text-[11.5px]"
                                onClick={selectMatched}
                                disabled={matchedEntries.length === 0}
                            >
                                {t.handover.select_visible}
                            </Button>
                            <Button
                                type="button"
                                variant="ghost"
                                size="sm"
                                className="h-7 px-2 text-[11.5px]"
                                onClick={clearSelection}
                                disabled={selectedIds.size === 0}
                            >
                                {t.handover.clear_selection}
                            </Button>
                        </div>
                    </div>

                    <div className="min-h-[180px] flex-1 overflow-y-auto rounded-lg border border-border bg-card">
                        {matchedEntries.length === 0 ? (
                            <div className="flex h-full flex-col items-center justify-center gap-2 py-10 text-muted-foreground">
                                <Inbox className="h-5 w-5 text-muted-foreground/50" />
                                <span className="text-[12.5px]">{t.dashboard.no_items}</span>
                            </div>
                        ) : (
                            <div className="divide-y divide-border/60">
                                {matchedEntries.map((entry) => {
                                    const category = normalizeCategoryId(entry.category);
                                    const meta =
                                        CATEGORY_META.find((item) => item.id === category) ??
                                        CATEGORY_META[4];
                                    const Icon = meta.icon;
                                    const subtitle = formatOpsSubtitle(entry);
                                    const tags = normalizeTags(entry.tags ?? []);
                                    const checked = selectedIds.has(entry.id);
                                    return (
                                        <label
                                            key={entry.id}
                                            className={cn(
                                                'flex cursor-pointer items-start gap-3 px-3 py-2.5 transition-colors hover:bg-muted/50',
                                                checked && 'bg-brand-soft/40'
                                            )}
                                        >
                                            <input
                                                type="checkbox"
                                                checked={checked}
                                                onChange={() => toggleEntry(entry.id)}
                                                className="mt-0.5 h-3.5 w-3.5 shrink-0 cursor-pointer accent-brand"
                                            />
                                            <span className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground">
                                                <Icon className="h-3.5 w-3.5" />
                                            </span>
                                            <div className="min-w-0 flex-1">
                                                <div className="flex items-baseline gap-2">
                                                    <span className="truncate text-[13px] font-medium text-foreground">
                                                        {entry.title}
                                                    </span>
                                                    <span className="shrink-0 text-[10.5px] text-muted-foreground/70">
                                                        {projectLabel(entryProjectId(entry))} ·{' '}
                                                        {t.create[meta.labelKey]}
                                                    </span>
                                                </div>
                                                {subtitle && (
                                                    <div className="truncate text-[12px] text-muted-foreground">
                                                        {subtitle}
                                                    </div>
                                                )}
                                                {tags.length > 0 && (
                                                    <div className="mt-1 flex flex-wrap gap-1">
                                                        {tags.map((tag) => (
                                                            <span
                                                                key={tag}
                                                                className="inline-flex items-center rounded bg-accent px-1.5 py-0.5 text-[10.5px] text-muted-foreground"
                                                            >
                                                                {tag}
                                                            </span>
                                                        ))}
                                                    </div>
                                                )}
                                            </div>
                                        </label>
                                    );
                                })}
                            </div>
                        )}
                    </div>

                    <div className="flex shrink-0 items-center justify-between gap-3 border-t border-border pt-3">
                        <span className="text-[11.5px] text-muted-foreground">
                            {selectedIds.size === 0 ? t.handover.no_entries_selected : ''}
                        </span>
                        <Button
                            type="button"
                            size="sm"
                            className="h-8 px-3 text-[12.5px]"
                            onClick={() => {
                                setError(null);
                                setStep(1);
                            }}
                            disabled={selectedIds.size === 0}
                        >
                            {t.handover.next_step}
                            <ArrowRight className="ml-1.5 h-3.5 w-3.5" />
                        </Button>
                    </div>
                </div>
            )}

            {step === 1 && (
                <div className="flex min-h-0 flex-1 flex-col">
                    <div className="min-h-0 flex-1 space-y-5 overflow-y-auto pr-1">
                        <div>
                            <div className="mb-2 px-1 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                                {t.handover.format_label}
                            </div>
                            <div
                                role="radiogroup"
                                aria-label={t.handover.format_label}
                                className="space-y-2"
                            >
                                {formatOptions.map((option) => {
                                    const Icon = option.icon;
                                    const selected = format === option.id;
                                    return (
                                        <button
                                            key={option.id}
                                            type="button"
                                            role="radio"
                                            aria-checked={selected}
                                            onClick={() => {
                                                setFormat(option.id);
                                                setError(null);
                                            }}
                                            className={cn(
                                                'flex w-full items-start gap-3 rounded-md border px-3.5 py-3 text-left transition-colors',
                                                selected
                                                    ? 'border-brand/40 bg-brand-soft/60'
                                                    : 'border-border bg-card hover:bg-accent/50'
                                            )}
                                        >
                                            <span
                                                className={cn(
                                                    'mt-0.5 flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border',
                                                    selected
                                                        ? 'border-brand'
                                                        : 'border-muted-foreground/40'
                                                )}
                                            >
                                                {selected && (
                                                    <span className="h-1.5 w-1.5 rounded-full bg-brand" />
                                                )}
                                            </span>
                                            <span className="min-w-0 flex-1">
                                                <span className="flex items-center gap-1.5 text-[13px] font-medium text-foreground">
                                                    <Icon
                                                        className={cn(
                                                            'h-3.5 w-3.5 shrink-0',
                                                            selected
                                                                ? 'text-brand'
                                                                : 'text-muted-foreground'
                                                        )}
                                                    />
                                                    {option.title}
                                                </span>
                                                <span className="mt-0.5 block text-[11.5px] leading-relaxed text-muted-foreground">
                                                    {option.description}
                                                </span>
                                            </span>
                                        </button>
                                    );
                                })}
                            </div>
                        </div>

                        <div>
                            <div className="mb-2 px-1 text-[11px] font-medium uppercase tracking-wider text-muted-foreground">
                                {t.handover.sensitive_fields}
                            </div>
                            <div className="overflow-hidden rounded-md border border-border bg-card">
                                {sensitiveOptions.map(
                                    ({ key, icon: Icon, label, checked, onChange }) => (
                                        <label
                                            key={key}
                                            className="flex cursor-pointer items-center gap-2.5 border-b border-border px-3.5 py-2.5 last:border-0 hover:bg-muted/40"
                                        >
                                            <input
                                                type="checkbox"
                                                checked={checked}
                                                onChange={(e) => onChange(e.target.checked)}
                                                className="h-3.5 w-3.5 cursor-pointer accent-brand"
                                            />
                                            <Icon className="h-3.5 w-3.5 text-muted-foreground" />
                                            <span className="text-[12.5px] text-foreground">
                                                {label}
                                            </span>
                                        </label>
                                    )
                                )}
                            </div>
                        </div>

                        {format === 'encrypted_html' ? (
                            <div className="space-y-3 rounded-md border border-border bg-card p-4">
                                <div className="flex items-start gap-2">
                                    <KeyRound className="mt-0.5 h-3.5 w-3.5 shrink-0 text-brand" />
                                    <div className="min-w-0">
                                        <h3 className="text-[12.5px] font-medium text-foreground">
                                            {t.handover.passphrase_title}
                                        </h3>
                                        <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted-foreground">
                                            {t.handover.passphrase_hint}
                                        </p>
                                    </div>
                                </div>

                                <div className="space-y-2">
                                    <div className="flex gap-1.5">
                                        <div className="relative min-w-0 flex-1">
                                            <Input
                                                type={showPassphrase ? 'text' : 'password'}
                                                value={passphrase}
                                                onChange={(e) => {
                                                    setPassphrase(e.target.value);
                                                    setError(null);
                                                }}
                                                placeholder={t.handover.passphrase_placeholder}
                                                autoComplete="new-password"
                                                spellCheck={false}
                                                className="h-8 pr-8 font-mono"
                                            />
                                            <button
                                                type="button"
                                                onClick={() => setShowPassphrase((prev) => !prev)}
                                                className="absolute right-1 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-muted-foreground transition-colors hover:text-foreground"
                                                aria-label={
                                                    showPassphrase
                                                        ? t.login.hide_password
                                                        : t.login.show_password
                                                }
                                                title={
                                                    showPassphrase
                                                        ? t.login.hide_password
                                                        : t.login.show_password
                                                }
                                            >
                                                {showPassphrase ? (
                                                    <EyeOff className="h-3.5 w-3.5" />
                                                ) : (
                                                    <Eye className="h-3.5 w-3.5" />
                                                )}
                                            </button>
                                        </div>
                                        <Button
                                            type="button"
                                            variant="outline"
                                            size="sm"
                                            className="h-8 shrink-0 px-2.5 text-[12px]"
                                            onClick={generateHandoverPassphrase}
                                        >
                                            <Wand2 className="mr-1.5 h-3.5 w-3.5" />
                                            {t.handover.passphrase_generate}
                                        </Button>
                                    </div>
                                    <div className="relative">
                                        <Input
                                            type={showPassphrase ? 'text' : 'password'}
                                            value={confirmPassphrase}
                                            onChange={(e) => {
                                                setConfirmPassphrase(e.target.value);
                                                setError(null);
                                            }}
                                            placeholder={t.handover.passphrase_confirm_placeholder}
                                            autoComplete="new-password"
                                            spellCheck={false}
                                            className="h-8 pr-8 font-mono"
                                        />
                                        <button
                                            type="button"
                                            onClick={() => setShowPassphrase((prev) => !prev)}
                                            className="absolute right-1 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-muted-foreground transition-colors hover:text-foreground"
                                            aria-label={
                                                showPassphrase
                                                    ? t.login.hide_password
                                                    : t.login.show_password
                                            }
                                            title={
                                                showPassphrase
                                                    ? t.login.hide_password
                                                    : t.login.show_password
                                            }
                                        >
                                            {showPassphrase ? (
                                                <EyeOff className="h-3.5 w-3.5" />
                                            ) : (
                                                <Eye className="h-3.5 w-3.5" />
                                            )}
                                        </button>
                                    </div>
                                    <div className="space-y-1">
                                        <div className="flex h-0.5 gap-0.5 overflow-hidden rounded-full">
                                            {[0, 1, 2, 3].map((level) => (
                                                <div
                                                    key={level}
                                                    className={cn(
                                                        'flex-1 transition-colors',
                                                        strengthBarColor(level)
                                                    )}
                                                />
                                            ))}
                                        </div>
                                        {passphrase.length > 0 && (
                                            <div className="flex justify-end">
                                                <span
                                                    className={cn(
                                                        'text-[10.5px] font-medium',
                                                        strengthColors[passwordStrength]
                                                    )}
                                                >
                                                    {strengthLabels[passwordStrength]}
                                                </span>
                                            </div>
                                        )}
                                    </div>
                                </div>
                            </div>
                        ) : (
                            <div className="space-y-2.5 rounded-md border border-amber-500/30 bg-amber-500/10 px-3.5 py-3">
                                <div className="flex items-start gap-2">
                                    <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                                    <div className="min-w-0">
                                        <h3 className="text-[12.5px] font-medium text-foreground">
                                            {t.handover.master_verify_title}
                                        </h3>
                                        <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted-foreground">
                                            {t.handover.master_verify_hint}
                                        </p>
                                    </div>
                                </div>
                                <div className="relative">
                                    <Input
                                        type={showMasterPassword ? 'text' : 'password'}
                                        value={masterPassword}
                                        onChange={(e) => {
                                            setMasterPassword(e.target.value);
                                            setError(null);
                                        }}
                                        placeholder={t.handover.master_verify_placeholder}
                                        autoComplete="current-password"
                                        className="h-8 pr-8"
                                    />
                                    <button
                                        type="button"
                                        onClick={() => setShowMasterPassword((prev) => !prev)}
                                        className="absolute right-1 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-muted-foreground transition-colors hover:text-foreground"
                                        aria-label={
                                            showMasterPassword
                                                ? t.login.hide_password
                                                : t.login.show_password
                                        }
                                        title={
                                            showMasterPassword
                                                ? t.login.hide_password
                                                : t.login.show_password
                                        }
                                    >
                                        {showMasterPassword ? (
                                            <EyeOff className="h-3.5 w-3.5" />
                                        ) : (
                                            <Eye className="h-3.5 w-3.5" />
                                        )}
                                    </button>
                                </div>
                            </div>
                        )}
                    </div>

                    {error && (
                        <div className="mt-3 flex shrink-0 items-start gap-2 rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2 text-[12px] text-destructive">
                            <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                            <span className="break-words leading-relaxed">{error}</span>
                        </div>
                    )}

                    <div className="mt-1 flex shrink-0 items-center justify-between gap-2 border-t border-border pt-3">
                        <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            onClick={handleBack}
                            disabled={exporting}
                        >
                            <ArrowLeft className="mr-1.5 h-3.5 w-3.5" />
                            {t.handover.prev_step}
                        </Button>
                        <Button
                            type="button"
                            size="sm"
                            className="h-8 px-3 text-[12.5px]"
                            onClick={() => void handleExport()}
                            disabled={exporting}
                        >
                            {exporting ? (
                                <Loader2 className="mr-1.5 h-3.5 w-3.5 animate-spin" />
                            ) : (
                                <Download className="mr-1.5 h-3.5 w-3.5" />
                            )}
                            {exporting ? t.handover.exporting : t.handover.export_action}
                        </Button>
                    </div>
                </div>
            )}

            {step === 2 && result && (
                <div className="flex min-h-0 flex-1 flex-col">
                    <div className="flex flex-1 flex-col items-center justify-center overflow-y-auto py-4 text-center">
                        <div className="mb-3 flex h-10 w-10 items-center justify-center rounded-full bg-success/10 text-success">
                            <CheckCircle2 className="h-5 w-5" />
                        </div>
                        <h3 className="text-[16px] font-semibold tracking-tight text-foreground">
                            {t.handover.done_title}
                        </h3>
                        <p className="mt-1 text-[12.5px] text-muted-foreground">
                            {t.handover.done_summary.replace(
                                '{count}',
                                String(result.exportedCount)
                            )}
                        </p>
                        <div className="mt-3 w-full rounded-md border border-border bg-panel px-3 py-2 text-left font-mono text-[11.5px] break-all text-foreground/90">
                            {result.path}
                        </div>

                        {result.format === 'encrypted_html' ? (
                            <div className="mt-3 w-full space-y-2.5">
                                <div className="flex items-start gap-2 rounded-md border border-brand/25 bg-brand-soft/60 px-3 py-2.5 text-left">
                                    <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-brand" />
                                    <p className="text-[11.5px] leading-relaxed text-foreground/80">
                                        {t.handover.done_encrypted_tip}
                                    </p>
                                </div>
                                <Button
                                    type="button"
                                    variant="outline"
                                    size="sm"
                                    className="h-8 w-full px-3 text-[12.5px]"
                                    onClick={() => void copyPassphrase()}
                                    disabled={!passphrase}
                                >
                                    <Copy className="mr-1.5 h-3.5 w-3.5" />
                                    {t.handover.done_copy_passphrase}
                                </Button>
                            </div>
                        ) : (
                            <div className="mt-3 flex w-full items-start gap-2 rounded-md border border-amber-500/30 bg-amber-500/10 px-3 py-2.5 text-left">
                                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                                <p className="text-[11.5px] leading-relaxed text-amber-700 dark:text-amber-400">
                                    {t.handover.done_plaintext_warning}
                                </p>
                            </div>
                        )}
                    </div>

                    <div className="flex shrink-0 justify-center border-t border-border pt-3">
                        <Button
                            type="button"
                            size="sm"
                            className="h-8 px-5 text-[12.5px]"
                            onClick={handleClose}
                        >
                            {t.handover.done_close}
                        </Button>
                    </div>
                </div>
            )}
        </div>
    );
}

export default HandoverExport;
