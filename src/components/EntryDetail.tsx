import { useEffect, useState, useCallback, useMemo, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import {
    ArrowLeft,
    Copy,
    Eye,
    EyeOff,
    Trash2,
    Loader2,
    Edit3,
    Save,
    X,
    Wand2,
    Star,
    RotateCcw,
    ExternalLink,
    ArrowBigUp,
    Tag,
} from 'lucide-react';
import { useAppStore } from '../store';
import { translations } from '@/lib/i18n';
import * as OTPAuth from 'otpauth';
import { toast } from 'sonner';
import PasswordGenerator from './PasswordGenerator';
import { checkPasswordStrength } from '@/lib/password';
import { copyToClipboardSafely } from '@/lib/clipboard';
import CategorySelector, { CATEGORIES } from './CategorySelector';
import type { Project } from '@/lib/projects';
import { TagInput } from './TagInput';
import { cn } from '@/lib/utils';
import { createPortal } from 'react-dom';
import { useCapsLock } from '@/hooks/useCapsLock';
import {
    DB_ENGINES,
    buildDatabaseDsn,
    buildSafeCliCommand,
    dbEngineLabel,
    defaultPortForCategory,
} from '@/lib/ops';

interface EntryDetailProps {
    id: string;
    onBack: () => void;
    onDelete: () => void;
    existingTags?: string[];
    projects?: Project[];
}

interface DetailData {
    id: string;
    title: string;
    username?: string;
    password_decrypted: string;
    notes_decrypted?: string;
    totp_secret_decrypted?: string;
    url?: string;
    category?: string;
    project_id?: string | null;
    is_favorite: boolean;
    deleted_at: string | null;
    created_at?: string | null;
    updated_at: string;
    tags?: string[];
    host?: string | null;
    port?: string | null;
    db_engine?: string | null;
    db_name?: string | null;
    ssh_private_key_decrypted?: string | null;
}

interface EditForm {
    title: string;
    username: string;
    password: string;
    url: string;
    notes: string;
    totpSecret: string;
    category: string;
    projectId: string;
    isFavorite: boolean;
    tags: string[];
    host: string;
    port: string;
    dbEngine: string;
    dbName: string;
    sshPrivateKey: string;
}

const EMPTY_EDIT_FORM: EditForm = {
    title: '',
    username: '',
    password: '',
    url: '',
    notes: '',
    totpSecret: '',
    category: 'login',
    projectId: '',
    isFavorite: false,
    tags: [],
    host: '',
    port: '',
    dbEngine: 'mysql',
    dbName: '',
    sshPrivateKey: '',
};

const DB_DEFAULT_PORTS: string[] = DB_ENGINES.map((engine) => engine.defaultPort).filter(
    (port) => port.length > 0
);

const SAFE_URL_PROTOCOLS = ['http:', 'https:', 'mailto:'];

/** Backend timestamps are RFC3339; fall back to the raw value if parsing fails. */
function formatTimestamp(value?: string | null): string {
    if (!value) return '';
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return value;
    return date.toLocaleString();
}

function Panel({ title, children }: { title: string; children: React.ReactNode }) {
    return (
        <div className="mb-5">
            <h3 className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground mb-2 px-1">
                {title}
            </h3>
            <div className="border border-border rounded-lg bg-panel">{children}</div>
        </div>
    );
}

function Field({
    label,
    children,
    actions,
    align = 'center',
}: {
    label: string;
    children: React.ReactNode;
    actions?: React.ReactNode;
    align?: 'center' | 'start';
}) {
    return (
        <div
            className={cn(
                'group flex gap-4 px-4 py-3 border-b border-border last:border-0 min-h-[52px]',
                align === 'start' ? 'items-start' : 'items-center'
            )}
        >
            <div
                className={cn(
                    'w-20 shrink-0 text-[12px] text-muted-foreground',
                    align === 'start' && 'pt-1'
                )}
            >
                {label}
            </div>
            <div className="flex-1 min-w-0 text-[13.5px]">{children}</div>
            {actions && (
                <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity shrink-0">
                    {actions}
                </div>
            )}
        </div>
    );
}

export default function EntryDetail({
    id,
    onBack,
    onDelete,
    existingTags,
    projects = [],
}: EntryDetailProps) {
    const [data, setData] = useState<DetailData | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState('');
    const [showPassword, setShowPassword] = useState(false);
    const [showSshKey, setShowSshKey] = useState(false);
    const [deleteConfirm, setDeleteConfirm] = useState(false);

    const [isEditing, setIsEditing] = useState(false);
    const [editForm, setEditForm] = useState<EditForm>(EMPTY_EDIT_FORM);
    const [saving, setSaving] = useState(false);
    const [showGenerator, setShowGenerator] = useState(false);
    const generatorBtnRef = useRef<HTMLButtonElement>(null);
    const [generatorPos, setGeneratorPos] = useState({ top: 0, right: 0 });

    const toggleGenerator = () => {
        if (!showGenerator && generatorBtnRef.current) {
            const rect = generatorBtnRef.current.getBoundingClientRect();
            setGeneratorPos({ top: rect.bottom + 6, right: window.innerWidth - rect.right });
        }
        setShowGenerator(!showGenerator);
    };

    const [totpCode, setTotpCode] = useState('');
    const [totpProgress, setTotpProgress] = useState(0);

    const language = useAppStore((state) => state.language);
    const clipboardClearDuration = useAppStore((state) => state.clipboardClearDuration);
    const t = translations[language];
    const capsLock = useCapsLock();

    const fetchDetail = useCallback(async () => {
        try {
            const res = await invoke<DetailData>('get_entry', { id });
            setData(res);
            setShowSshKey(false);
        } catch (e) {
            setError(String(e));
        } finally {
            setLoading(false);
        }
    }, [id]);

    useEffect(() => {
        fetchDetail();
    }, [fetchDetail]);

    // The decrypted password only lives in component state while the user is
    // actually editing — otherwise the plaintext would sit in memory for the
    // whole lifetime of the detail view.
    const startEditing = () => {
        if (!data) return;
        setEditForm({
            title: data.title,
            username: data.username || '',
            password: data.password_decrypted,
            url: data.url || '',
            notes: data.notes_decrypted || '',
            totpSecret: data.totp_secret_decrypted || '',
            category: data.category || 'login',
            projectId: data.project_id || projects[0]?.id || '',
            isFavorite: data.is_favorite,
            tags: data.tags ?? [],
            host: data.host || '',
            port: data.port || '',
            dbEngine: data.db_engine || 'mysql',
            dbName: data.db_name || '',
            sshPrivateKey: data.ssh_private_key_decrypted || '',
        });
        setShowSshKey(false);
        setIsEditing(true);
    };

    const cancelEditing = () => {
        setIsEditing(false);
        setEditForm(EMPTY_EDIT_FORM);
        setShowGenerator(false);
    };

    const handleEditCategoryChange = (next: string) => {
        setEditForm((form) => {
            if (form.category === next) return form;
            let nextPort = form.port;
            if (next === 'server') {
                const trimmed = form.port.trim();
                if (!trimmed || DB_DEFAULT_PORTS.includes(trimmed)) {
                    nextPort = defaultPortForCategory('server');
                }
            } else if (next === 'database') {
                const trimmed = form.port.trim();
                if (!trimmed || trimmed === '22') {
                    nextPort = defaultPortForCategory('database', form.dbEngine);
                }
            }
            return { ...form, category: next, port: nextPort };
        });
    };

    const handleEditDbEngineChange = (nextEngine: string) => {
        setEditForm((form) => {
            const previousDefault = defaultPortForCategory('database', form.dbEngine);
            let nextPort = form.port;
            if (form.category === 'database') {
                const trimmed = form.port.trim();
                if (!trimmed || trimmed === previousDefault) {
                    nextPort = defaultPortForCategory('database', nextEngine);
                }
            }
            return { ...form, dbEngine: nextEngine, port: nextPort };
        });
    };

    // Build the TOTP object once per secret instead of once per second, and
    // keep the progress bar in its own state so the code only recomputes when
    // the time step actually rolls over.
    const totp = useMemo(() => {
        const secret = data?.totp_secret_decrypted;
        if (!secret) return null;
        try {
            return new OTPAuth.TOTP({
                algorithm: 'SHA1',
                digits: 6,
                period: 30,
                secret: OTPAuth.Secret.fromBase32(secret.replace(/\s/g, '').toUpperCase()),
            });
        } catch (err) {
            console.error('TOTP Error', err);
            return null;
        }
    }, [data?.totp_secret_decrypted]);

    useEffect(() => {
        if (!data?.totp_secret_decrypted) {
            setTotpCode('');
            setTotpProgress(0);
            return;
        }
        if (!totp) {
            setTotpCode('INVALID');
            setTotpProgress(0);
            return;
        }
        const tick = () => {
            const now = Date.now() / 1000;
            const period = totp.period || 30;
            const elapsed = now % period;
            setTotpProgress(1 - elapsed / period);
            // Only regenerate when the 30s window actually changes.
            setTotpCode((prev) => {
                try {
                    const next = totp.generate();
                    return next === prev ? prev : next;
                } catch (err) {
                    console.error('TOTP Error', err);
                    return 'INVALID';
                }
            });
        };
        tick();
        const interval = setInterval(tick, 1000);
        return () => clearInterval(interval);
    }, [data?.totp_secret_decrypted, totp]);

    const copyToClipboard = async (text: string) => {
        try {
            await copyToClipboardSafely(text, clipboardClearDuration, () => {
                toast.info(t.detail.toast_clipboard_cleared, { duration: 2000 });
            });
            toast.success(t.detail.toast_copied, { duration: 1500 });
        } catch (err) {
            console.error('Failed to copy to clipboard', err);
            toast.error(t.detail.toast_copy_failed);
        }
    };

    const handleOpenUrl = async () => {
        if (!data?.url) return;
        let parsed: URL;
        try {
            parsed = new URL(data.url);
        } catch {
            // Allow bare domains like "example.com" by retrying with https://
            try {
                parsed = new URL(`https://${data.url}`);
            } catch {
                toast.error(t.detail.toast_open_failed);
                return;
            }
        }
        if (!SAFE_URL_PROTOCOLS.includes(parsed.protocol)) {
            toast.error(t.detail.toast_open_blocked);
            return;
        }
        try {
            await openUrl(parsed.toString());
        } catch (err) {
            console.error('Failed to open URL', err);
            toast.error(t.detail.toast_open_failed);
        }
    };

    const handleDelete = async () => {
        try {
            if (data?.deleted_at) await invoke('permanent_delete_entry', { id });
            else await invoke('delete_entry', { id });
            onDelete();
        } catch (e) {
            setError(String(e));
        }
    };

    const handleRestore = async () => {
        try {
            await invoke('restore_entry', { id });
            fetchDetail();
            onDelete();
        } catch (e) {
            setError(String(e));
        }
    };

    const handleSave = async () => {
        setSaving(true);
        try {
            await invoke('update_entry', {
                id,
                payload: {
                    title: editForm.title,
                    username: editForm.username || null,
                    passwordClear: editForm.password,
                    notesClear: editForm.notes || null,
                    totpSecretClear: editForm.totpSecret || null,
                    url: editForm.url || null,
                    category: editForm.category,
                    projectId: editForm.projectId || null,
                    tags: editForm.tags,
                    host: editForm.host.trim() || null,
                    port: editForm.port.trim() || null,
                    dbEngine: editForm.category === 'database' ? editForm.dbEngine || null : null,
                    dbName:
                        editForm.category === 'database' ? editForm.dbName.trim() || null : null,
                    sshPrivateKeyClear:
                        editForm.category === 'server' && editForm.sshPrivateKey.trim()
                            ? editForm.sshPrivateKey
                            : null,
                    isFavorite: editForm.isFavorite,
                },
            });
            setIsEditing(false);
            setEditForm(EMPTY_EDIT_FORM);
            fetchDetail();
        } catch (e) {
            setError(String(e));
        } finally {
            setSaving(false);
        }
    };

    const toggleFavorite = async () => {
        if (!data) return;
        const newVal = !data.is_favorite;
        setData({ ...data, is_favorite: newVal });
        setEditForm((form) => ({ ...form, isFavorite: newVal }));
        try {
            // Tauri maps the Rust `is_favorite` parameter to `isFavorite` on the
            // JS side — sending snake_case here silently made the call a no-op.
            await invoke('toggle_favorite', { id, isFavorite: newVal });
        } catch (e) {
            console.error(e);
            setData({ ...data, is_favorite: !newVal });
            setEditForm((form) => ({ ...form, isFavorite: !newVal }));
        }
    };

    if (loading)
        return (
            <div className="flex justify-center items-center h-full">
                <Loader2 className="h-4 w-4 animate-spin text-muted-foreground" />
            </div>
        );
    if (error)
        return (
            <div className="text-destructive p-4 text-[13px]">
                {t.common.error}: {error}
            </div>
        );
    if (!data) return null;

    const isTrash = !!data.deleted_at;
    const isOpsCategory = data.category === 'server' || data.category === 'database';
    const showConnection = isOpsCategory || !!(data.host && data.host.trim());
    const sshKey = data.ssh_private_key_decrypted || '';
    const showSshKeyPanel = data.category === 'server' && !!sshKey;
    const cliCommand = buildSafeCliCommand(data);
    const dsn =
        data.category === 'database'
            ? buildDatabaseDsn({ ...data, password: data.password_decrypted })
            : null;
    const categoryMeta = CATEGORIES.find((cat) => cat.id === (data.category || 'login'));
    const categoryLabel = categoryMeta
        ? t.create[categoryMeta.labelKey]
        : data.category || t.create.cat_login;
    const currentProject = projects.find(
        (project) => project.id === (data.project_id || 'default')
    );
    const projectLabel = currentProject?.name.trim() || t.sidebar.default_project;
    const showEditWebsite =
        editForm.category === 'login' ||
        editForm.category === 'other' ||
        editForm.category === 'secure_note' ||
        editForm.url.trim() !== '';

    return (
        <div className="h-full flex flex-col">
            {isTrash && (
                <div className="bg-destructive/10 text-destructive text-[12px] py-2 px-3 text-center rounded-md mb-4 border border-destructive/20">
                    {t.detail.trash_warning}
                </div>
            )}

            <div className="mb-6">
                <div className="flex items-start justify-between gap-3">
                    <div className="flex items-center gap-2.5 min-w-0">
                        <Button
                            variant="ghost"
                            size="icon"
                            onClick={onBack}
                            className="h-7 w-7 text-muted-foreground hover:text-foreground -ml-1 shrink-0"
                        >
                            <ArrowLeft className="h-4 w-4" />
                        </Button>

                        {!isEditing ? (
                            <div className="flex items-center gap-2 min-w-0">
                                <h2 className="text-[20px] font-semibold tracking-tight text-foreground truncate">
                                    {data.title}
                                </h2>
                                <Button
                                    variant="ghost"
                                    size="icon"
                                    className={cn(
                                        'h-7 w-7 text-muted-foreground hover:text-brand shrink-0',
                                        data.is_favorite && 'text-brand'
                                    )}
                                    onClick={toggleFavorite}
                                >
                                    <Star
                                        className={cn(
                                            'h-4 w-4',
                                            data.is_favorite && 'fill-current'
                                        )}
                                    />
                                </Button>
                            </div>
                        ) : (
                            <Input
                                value={editForm.title}
                                onChange={(e) =>
                                    setEditForm({ ...editForm, title: e.target.value })
                                }
                                className="h-9 w-80 text-[16px] font-semibold"
                                placeholder={t.create.label_title}
                                autoFocus
                            />
                        )}
                    </div>

                    <div className="flex items-center gap-1.5 shrink-0">
                        {isEditing ? (
                            <>
                                <Button size="sm" onClick={handleSave} disabled={saving}>
                                    {saving ? (
                                        <Loader2 className="h-3.5 w-3.5 animate-spin mr-1.5" />
                                    ) : (
                                        <Save className="h-3.5 w-3.5 mr-1.5" />
                                    )}
                                    {t.create.button_save}
                                </Button>
                                <Button variant="ghost" size="sm" onClick={cancelEditing}>
                                    <X className="h-3.5 w-3.5 mr-1.5" />
                                    {t.detail.button_cancel}
                                </Button>
                            </>
                        ) : !deleteConfirm ? (
                            <>
                                {isTrash ? (
                                    <Button
                                        variant="ghost"
                                        size="sm"
                                        onClick={handleRestore}
                                        className="gap-1.5"
                                    >
                                        <RotateCcw className="h-3.5 w-3.5" />
                                        {t.detail.button_restore}
                                    </Button>
                                ) : (
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        onClick={startEditing}
                                        className="h-8 w-8 text-muted-foreground hover:text-foreground"
                                        title={t.common.edit}
                                    >
                                        <Edit3 className="h-3.5 w-3.5" />
                                    </Button>
                                )}
                                <Button
                                    variant="ghost"
                                    size="icon"
                                    onClick={() => setDeleteConfirm(true)}
                                    className="h-8 w-8 text-muted-foreground hover:text-destructive"
                                    title={t.common.delete}
                                >
                                    <Trash2 className="h-3.5 w-3.5" />
                                </Button>
                            </>
                        ) : (
                            <div className="flex items-center gap-2">
                                <span className="text-[12px] text-destructive">
                                    {isTrash
                                        ? t.detail.confirm_permanent_delete
                                        : t.detail.confirm_delete}
                                </span>
                                <Button
                                    variant="destructive"
                                    size="sm"
                                    onClick={handleDelete}
                                    className="h-8 px-2.5 text-[12px]"
                                >
                                    {t.detail.button_delete}
                                </Button>
                                <Button
                                    variant="ghost"
                                    size="sm"
                                    onClick={() => setDeleteConfirm(false)}
                                    className="h-8 px-2 text-[12px]"
                                >
                                    {t.detail.button_cancel}
                                </Button>
                            </div>
                        )}
                    </div>
                </div>

                {!isEditing && data.tags && data.tags.length > 0 && (
                    <div className="mt-2 flex flex-wrap items-center gap-1.5 pl-9">
                        {data.tags.map((tag) => (
                            <span
                                key={tag}
                                className="inline-flex max-w-full items-center gap-1 rounded bg-accent px-2 py-0.5 text-[11.5px] text-foreground"
                            >
                                <Tag className="h-3 w-3 shrink-0 text-muted-foreground" />
                                <span className="truncate">{tag}</span>
                            </span>
                        ))}
                    </div>
                )}
            </div>

            <div className="flex-1 overflow-auto">
                {isEditing && (
                    <Panel title={t.create.section_organization}>
                        {projects.length > 0 && (
                            <Field label={t.create.label_project}>
                                <select
                                    value={editForm.projectId}
                                    onChange={(e) =>
                                        setEditForm((form) => ({
                                            ...form,
                                            projectId: e.target.value,
                                        }))
                                    }
                                    className="h-8 w-full rounded-md border border-input bg-transparent px-2 text-[13px] focus-visible:outline-none focus-visible:ring-1.5 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
                                >
                                    {projects.map((project) => (
                                        <option key={project.id} value={project.id}>
                                            {project.name.trim() || t.sidebar.default_project}
                                        </option>
                                    ))}
                                </select>
                            </Field>
                        )}
                        <Field label={t.detail.label_category}>
                            <CategorySelector
                                value={editForm.category || 'login'}
                                onChange={handleEditCategoryChange}
                            />
                        </Field>
                        <Field label={t.detail.label_tags}>
                            <TagInput
                                value={editForm.tags}
                                onChange={(tags) => setEditForm((form) => ({ ...form, tags }))}
                                suggestions={existingTags}
                                placeholder={t.create.placeholder_tags}
                            />
                        </Field>
                    </Panel>
                )}

                <Panel title={t.detail.section_credentials || 'Login'}>
                    <Field
                        label={t.detail.label_username}
                        actions={
                            !isEditing && data.username ? (
                                <Button
                                    variant="ghost"
                                    size="icon"
                                    onClick={() => copyToClipboard(data.username!)}
                                    className="h-7 w-7 text-muted-foreground hover:text-foreground"
                                >
                                    <Copy className="h-3.5 w-3.5" />
                                </Button>
                            ) : undefined
                        }
                    >
                        {isEditing ? (
                            <Input
                                value={editForm.username}
                                onChange={(e) =>
                                    setEditForm({ ...editForm, username: e.target.value })
                                }
                                className="h-8"
                                placeholder={t.create.label_username}
                            />
                        ) : (
                            <span className="truncate select-all block">
                                {data.username || (
                                    <span className="text-muted-foreground/60">—</span>
                                )}
                            </span>
                        )}
                    </Field>

                    <Field
                        label={t.detail.label_password}
                        actions={
                            !isEditing ? (
                                <>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        className="h-7 w-7 text-muted-foreground hover:text-foreground"
                                        onClick={() => setShowPassword(!showPassword)}
                                    >
                                        {showPassword ? (
                                            <EyeOff className="h-3.5 w-3.5" />
                                        ) : (
                                            <Eye className="h-3.5 w-3.5" />
                                        )}
                                    </Button>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        onClick={() => copyToClipboard(data.password_decrypted)}
                                        className="h-7 w-7 text-muted-foreground hover:text-foreground"
                                    >
                                        <Copy className="h-3.5 w-3.5" />
                                    </Button>
                                </>
                            ) : undefined
                        }
                    >
                        {isEditing ? (
                            <div className="space-y-1.5">
                                <div className="flex gap-1.5 relative">
                                    <div className="relative flex-1">
                                        <Input
                                            type="text"
                                            value={editForm.password}
                                            onChange={(e) =>
                                                setEditForm({
                                                    ...editForm,
                                                    password: e.target.value,
                                                })
                                            }
                                            className={cn('h-8 font-mono', capsLock && 'pr-8')}
                                            placeholder={t.create.label_password}
                                        />
                                        {capsLock && (
                                            <span
                                                className="absolute right-1.5 top-1/2 -translate-y-1/2 inline-flex items-center rounded bg-yellow-500/15 text-yellow-600 dark:text-yellow-500 text-[10px] font-medium px-1 py-0.5"
                                                title={t.login.caps_lock_on}
                                            >
                                                <ArrowBigUp className="h-3 w-3" />
                                            </span>
                                        )}
                                    </div>
                                    <Button
                                        ref={generatorBtnRef}
                                        variant="outline"
                                        size="icon"
                                        className={cn(
                                            'h-8 w-8 shrink-0',
                                            showGenerator && 'bg-accent'
                                        )}
                                        onClick={toggleGenerator}
                                    >
                                        <Wand2 className="h-3.5 w-3.5" />
                                    </Button>
                                    {showGenerator &&
                                        createPortal(
                                            <>
                                                <div
                                                    className="fixed inset-0 z-[9998]"
                                                    onClick={() => setShowGenerator(false)}
                                                />
                                                <div
                                                    className="fixed z-[9999]"
                                                    style={{
                                                        top: generatorPos.top,
                                                        right: generatorPos.right,
                                                    }}
                                                >
                                                    <PasswordGenerator
                                                        onSelect={(pwd) => {
                                                            setEditForm({
                                                                ...editForm,
                                                                password: pwd,
                                                            });
                                                            setShowGenerator(false);
                                                        }}
                                                    />
                                                </div>
                                            </>,
                                            document.body
                                        )}
                                </div>
                                <div className="flex gap-0.5 h-0.5 rounded-full overflow-hidden">
                                    {[0, 1, 2, 3].map((level) => {
                                        const strength = checkPasswordStrength(editForm.password);
                                        let color = 'bg-border';
                                        if (editForm.password.length > 0) {
                                            if (strength === 0)
                                                color = level === 0 ? 'bg-red-500' : 'bg-border';
                                            if (strength === 1)
                                                color = level <= 1 ? 'bg-yellow-500' : 'bg-border';
                                            if (strength === 2)
                                                color = level <= 2 ? 'bg-blue-500' : 'bg-border';
                                            if (strength === 3) color = 'bg-green-500';
                                        }
                                        return (
                                            <div
                                                key={level}
                                                className={cn('flex-1 transition-colors', color)}
                                            />
                                        );
                                    })}
                                </div>
                            </div>
                        ) : (
                            <span className="font-mono tracking-wider truncate block">
                                {showPassword ? data.password_decrypted : '••••••••••••'}
                            </span>
                        )}
                    </Field>

                    {(!isEditing || showEditWebsite) && (
                        <Field
                            label={t.detail.label_website}
                            actions={
                                !isEditing && data.url ? (
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        onClick={() => copyToClipboard(data.url!)}
                                        className="h-7 w-7 text-muted-foreground hover:text-foreground"
                                    >
                                        <Copy className="h-3.5 w-3.5" />
                                    </Button>
                                ) : undefined
                            }
                        >
                            {isEditing ? (
                                <Input
                                    value={editForm.url}
                                    onChange={(e) =>
                                        setEditForm({ ...editForm, url: e.target.value })
                                    }
                                    className="h-8"
                                    placeholder={t.create.placeholder_website}
                                />
                            ) : data.url ? (
                                <button
                                    className="flex items-center gap-1.5 hover:underline truncate w-full text-left"
                                    onClick={handleOpenUrl}
                                >
                                    <ExternalLink className="h-3 w-3 shrink-0 text-muted-foreground" />
                                    <span className="truncate">{data.url}</span>
                                </button>
                            ) : (
                                <span className="text-muted-foreground/60">—</span>
                            )}
                        </Field>
                    )}

                    {!isEditing && (
                        <Field label={t.create.label_project}>
                            <span>{projectLabel}</span>
                        </Field>
                    )}

                    {!isEditing && (
                        <Field label={t.detail.label_category}>
                            <span>{categoryLabel}</span>
                        </Field>
                    )}
                </Panel>

                {isEditing && editForm.category === 'server' && (
                    <Panel title={t.detail.section_connection}>
                        <Field label={t.detail.label_host}>
                            <Input
                                value={editForm.host}
                                onChange={(e) => setEditForm({ ...editForm, host: e.target.value })}
                                placeholder={t.create.placeholder_host}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.detail.label_port}>
                            <Input
                                value={editForm.port}
                                onChange={(e) => setEditForm({ ...editForm, port: e.target.value })}
                                placeholder={t.create.placeholder_port}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.detail.label_ssh_key} align="start">
                            <textarea
                                className="w-full bg-transparent font-mono text-[12px] min-h-[96px] resize-y leading-relaxed focus-visible:outline-none"
                                value={editForm.sshPrivateKey}
                                onChange={(e) =>
                                    setEditForm({ ...editForm, sshPrivateKey: e.target.value })
                                }
                                placeholder={t.create.placeholder_ssh_key}
                                spellCheck={false}
                            />
                        </Field>
                    </Panel>
                )}

                {isEditing && editForm.category === 'database' && (
                    <Panel title={t.detail.section_connection}>
                        <Field label={t.detail.label_db_engine}>
                            <select
                                value={editForm.dbEngine}
                                onChange={(e) => handleEditDbEngineChange(e.target.value)}
                                className="h-8 w-full rounded-md border border-input bg-transparent px-2 text-[13px] focus-visible:outline-none focus-visible:ring-1.5 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
                            >
                                {DB_ENGINES.map((engine) => (
                                    <option key={engine.id} value={engine.id}>
                                        {engine.label}
                                    </option>
                                ))}
                            </select>
                        </Field>
                        <Field label={t.detail.label_host}>
                            <Input
                                value={editForm.host}
                                onChange={(e) => setEditForm({ ...editForm, host: e.target.value })}
                                placeholder={t.create.placeholder_host}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.detail.label_port}>
                            <Input
                                value={editForm.port}
                                onChange={(e) => setEditForm({ ...editForm, port: e.target.value })}
                                placeholder={t.create.placeholder_port}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.detail.label_db_name}>
                            <Input
                                value={editForm.dbName}
                                onChange={(e) =>
                                    setEditForm({ ...editForm, dbName: e.target.value })
                                }
                                placeholder={t.create.placeholder_db_name}
                                className="h-8 font-mono"
                            />
                        </Field>
                    </Panel>
                )}

                {!isEditing && showConnection && (
                    <Panel title={t.detail.section_connection}>
                        {data.category === 'database' && (
                            <Field label={t.detail.label_db_engine}>
                                <span>{dbEngineLabel(data.db_engine)}</span>
                            </Field>
                        )}
                        <Field
                            label={t.detail.label_host}
                            actions={
                                data.host ? (
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        onClick={() => copyToClipboard(data.host!)}
                                        className="h-7 w-7 text-muted-foreground hover:text-foreground"
                                    >
                                        <Copy className="h-3.5 w-3.5" />
                                    </Button>
                                ) : undefined
                            }
                        >
                            <span className="font-mono truncate select-all block">
                                {data.host || <span className="text-muted-foreground/60">—</span>}
                            </span>
                        </Field>
                        <Field label={t.detail.label_port}>
                            <span className="font-mono select-all block">
                                {data.port || <span className="text-muted-foreground/60">—</span>}
                            </span>
                        </Field>
                        {data.category === 'database' && (
                            <Field
                                label={t.detail.label_db_name}
                                actions={
                                    data.db_name ? (
                                        <Button
                                            variant="ghost"
                                            size="icon"
                                            onClick={() => copyToClipboard(data.db_name!)}
                                            className="h-7 w-7 text-muted-foreground hover:text-foreground"
                                        >
                                            <Copy className="h-3.5 w-3.5" />
                                        </Button>
                                    ) : undefined
                                }
                            >
                                <span className="font-mono truncate select-all block">
                                    {data.db_name || (
                                        <span className="text-muted-foreground/60">—</span>
                                    )}
                                </span>
                            </Field>
                        )}

                        {cliCommand && (
                            <div className="px-4 py-3 space-y-2">
                                <div className="flex items-center justify-between gap-2">
                                    <span className="text-[12px] text-muted-foreground">
                                        {t.dashboard.label_cli}
                                    </span>
                                    <Button
                                        size="sm"
                                        variant="outline"
                                        className="h-7 px-2.5 text-[12px]"
                                        onClick={() => copyToClipboard(cliCommand)}
                                    >
                                        <Copy className="h-3.5 w-3.5 mr-1.5" />
                                        {t.detail.copy_cli}
                                    </Button>
                                </div>
                                <code className="block rounded-md border border-border bg-muted/40 px-3 py-2 font-mono text-[12px] break-all whitespace-pre-wrap select-all text-foreground">
                                    {cliCommand}
                                </code>
                                <p className="text-[11px] text-muted-foreground">
                                    {t.detail.cli_safe_hint}
                                </p>
                            </div>
                        )}

                        {data.category === 'database' && dsn && (
                            <div className="border-t border-border px-4 py-3 flex flex-wrap items-center justify-between gap-2">
                                <p className="text-[11px] text-muted-foreground">
                                    {t.detail.dsn_warning_hint}
                                </p>
                                <Button
                                    size="sm"
                                    variant="outline"
                                    className="h-7 px-2.5 text-[12px]"
                                    onClick={() => copyToClipboard(dsn)}
                                >
                                    <Copy className="h-3.5 w-3.5 mr-1.5" />
                                    {t.detail.copy_dsn}
                                </Button>
                            </div>
                        )}
                    </Panel>
                )}

                {!isEditing && showSshKeyPanel && (
                    <Panel title={t.detail.section_ssh_key}>
                        <div className="px-4 py-3 space-y-2">
                            <div className="flex items-center justify-between gap-2">
                                <Button
                                    variant="ghost"
                                    size="sm"
                                    className="h-7 px-2 text-[12px] text-muted-foreground hover:text-foreground"
                                    onClick={() => setShowSshKey((v) => !v)}
                                >
                                    {showSshKey ? (
                                        <EyeOff className="h-3.5 w-3.5 mr-1.5" />
                                    ) : (
                                        <Eye className="h-3.5 w-3.5 mr-1.5" />
                                    )}
                                    {showSshKey ? t.detail.hide_ssh_key : t.detail.show_ssh_key}
                                </Button>
                                <Button
                                    variant="outline"
                                    size="sm"
                                    className="h-7 px-2.5 text-[12px]"
                                    onClick={() => copyToClipboard(sshKey)}
                                >
                                    <Copy className="h-3.5 w-3.5 mr-1.5" />
                                    {t.detail.copy_ssh_key}
                                </Button>
                            </div>
                            {showSshKey ? (
                                <pre className="font-mono text-[12px] leading-relaxed whitespace-pre-wrap break-all rounded-md border border-border bg-muted/40 p-3 max-h-64 overflow-auto select-all text-foreground">
                                    {sshKey}
                                </pre>
                            ) : (
                                <p className="text-[12px] font-mono text-muted-foreground tracking-widest">
                                    ••••••••••••••••••••••••••••
                                </p>
                            )}
                        </div>
                    </Panel>
                )}

                {(isEditing || data.totp_secret_decrypted) && (
                    <Panel title={t.detail.section_2fa || 'Two-Factor'}>
                        <Field
                            label={t.detail.label_totp}
                            actions={
                                !isEditing && data.totp_secret_decrypted ? (
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        onClick={() => copyToClipboard(totpCode)}
                                        className="h-7 w-7 text-muted-foreground hover:text-foreground"
                                    >
                                        <Copy className="h-3.5 w-3.5" />
                                    </Button>
                                ) : undefined
                            }
                        >
                            {isEditing ? (
                                <Input
                                    value={editForm.totpSecret}
                                    onChange={(e) =>
                                        setEditForm({
                                            ...editForm,
                                            totpSecret: e.target.value
                                                .replace(/\s/g, '')
                                                .toUpperCase(),
                                        })
                                    }
                                    placeholder={t.create.placeholder_totp}
                                    className="h-8 font-mono tracking-widest placeholder:tracking-normal placeholder:font-sans"
                                />
                            ) : (
                                <button
                                    className="flex items-center gap-3 cursor-pointer w-full text-left"
                                    onClick={() => copyToClipboard(totpCode)}
                                >
                                    <div className="font-mono text-[22px] font-medium tracking-[0.18em] tabular-nums flex gap-2">
                                        <span>{totpCode.slice(0, 3)}</span>
                                        <span>{totpCode.slice(3)}</span>
                                    </div>
                                    <div className="h-1 w-20 bg-border rounded-full overflow-hidden">
                                        <div
                                            className="h-full bg-brand transition-all duration-1000 ease-linear"
                                            style={{ width: `${totpProgress * 100}%` }}
                                        />
                                    </div>
                                </button>
                            )}
                        </Field>
                    </Panel>
                )}

                <Panel title={t.detail.section_notes || 'Notes'}>
                    <div className="px-4 py-3">
                        {isEditing ? (
                            <textarea
                                className="w-full bg-transparent text-[13.5px] focus-visible:outline-none resize-y min-h-[100px] leading-relaxed"
                                value={editForm.notes}
                                onChange={(e) =>
                                    setEditForm({ ...editForm, notes: e.target.value })
                                }
                                placeholder={t.detail.no_notes}
                            />
                        ) : (
                            <div className="text-[13.5px] whitespace-pre-wrap leading-relaxed text-foreground/90 min-h-[1.5em]">
                                {data.notes_decrypted || (
                                    <span className="text-muted-foreground/60">
                                        {t.detail.no_notes}
                                    </span>
                                )}
                            </div>
                        )}
                    </div>
                </Panel>

                <div className="flex flex-wrap gap-x-4 gap-y-1 px-1 pb-6 text-[11px] text-muted-foreground/70">
                    {data.created_at && (
                        <span>
                            {t.detail.created} {formatTimestamp(data.created_at)}
                        </span>
                    )}
                    <span>
                        {t.detail.updated} {formatTimestamp(data.updated_at)}
                    </span>
                </div>
            </div>
        </div>
    );
}
