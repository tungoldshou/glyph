import { useState, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { ArrowLeft, Wand2, Save, Loader2, ArrowBigUp } from 'lucide-react';
import { useAppStore } from '../store';
import { translations } from '@/lib/i18n';
import PasswordGenerator from './PasswordGenerator';
import { checkPasswordStrength } from '@/lib/password';
import { useCapsLock } from '@/hooks/useCapsLock';
import CategorySelector from './CategorySelector';
import { TagInput } from './TagInput';
import { cn } from '@/lib/utils';
import { DB_ENGINES, defaultPortForCategory } from '@/lib/ops';
import type { Project } from '@/lib/projects';
import { createPortal } from 'react-dom';

interface CreateEntryProps {
    onBack: () => void;
    onSuccess: () => void;
    existingTags?: string[];
    projects?: Project[];
    defaultProjectId?: string | null;
}

const DB_DEFAULT_PORTS: string[] = DB_ENGINES.map((engine) => engine.defaultPort).filter(
    (port) => port.length > 0
);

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
    required,
    align = 'center',
    children,
}: {
    label: string;
    required?: boolean;
    align?: 'center' | 'start';
    children: React.ReactNode;
}) {
    return (
        <div
            className={cn(
                'flex gap-4 px-4 py-3 border-b border-border last:border-0 min-h-[52px]',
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
                {required && <span className="text-destructive ml-0.5">*</span>}
            </div>
            <div className="flex-1 min-w-0">{children}</div>
        </div>
    );
}

export default function CreateEntry({
    onBack,
    onSuccess,
    existingTags,
    projects = [],
    defaultProjectId,
}: CreateEntryProps) {
    const [projectId, setProjectId] = useState(defaultProjectId || projects[0]?.id || '');
    const [title, setTitle] = useState('');
    const [username, setUsername] = useState('');
    const [password, setPassword] = useState('');
    const [url, setUrl] = useState('');
    const [notes, setNotes] = useState('');
    const [category, setCategory] = useState('login');
    const [totpSecret, setTotpSecret] = useState('');
    const [tags, setTags] = useState<string[]>([]);
    const [host, setHost] = useState('');
    const [port, setPort] = useState('');
    const [dbEngine, setDbEngine] = useState('mysql');
    const [dbName, setDbName] = useState('');
    const [sshPrivateKey, setSshPrivateKey] = useState('');
    const [loading, setLoading] = useState(false);
    const [error, setError] = useState('');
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

    const language = useAppStore((state) => state.language);
    const t = translations[language];
    const capsLock = useCapsLock();

    const handleCategoryChange = (next: string) => {
        setCategory(next);
        if (next === category) return;

        if (next === 'server') {
            setPort((prev) => {
                const trimmed = prev.trim();
                if (!trimmed || DB_DEFAULT_PORTS.includes(trimmed)) {
                    return defaultPortForCategory('server');
                }
                return prev;
            });
        } else if (next === 'database') {
            setPort((prev) => {
                const trimmed = prev.trim();
                if (!trimmed || trimmed === '22') {
                    return defaultPortForCategory('database', dbEngine);
                }
                return prev;
            });
        }
    };

    const handleDbEngineChange = (nextEngine: string) => {
        const previousDefault = defaultPortForCategory('database', dbEngine);
        setDbEngine(nextEngine);
        if (category !== 'database') return;
        setPort((prev) => {
            const trimmed = prev.trim();
            if (!trimmed || trimmed === previousDefault) {
                return defaultPortForCategory('database', nextEngine);
            }
            return prev;
        });
    };

    const handleSubmit = async (e: React.FormEvent) => {
        e.preventDefault();
        setLoading(true);
        setError('');
        try {
            await invoke('create_entry', {
                payload: {
                    title,
                    username: username || null,
                    passwordClear: password,
                    notesClear: notes || null,
                    totpSecretClear: totpSecret || null,
                    url: url || null,
                    category,
                    projectId: projectId || null,
                    tags,
                    host: host.trim() || null,
                    port: port.trim() || null,
                    dbEngine: category === 'database' ? dbEngine || null : null,
                    dbName: category === 'database' ? dbName.trim() || null : null,
                    sshPrivateKeyClear:
                        category === 'server' && sshPrivateKey.trim() ? sshPrivateKey : null,
                    isFavorite: false,
                },
            });
            onSuccess();
        } catch (err) {
            setError(String(err));
        } finally {
            setLoading(false);
        }
    };

    const showWebsite =
        category === 'login' ||
        category === 'other' ||
        category === 'secure_note' ||
        url.trim() !== '';
    const showTotp =
        category === 'login' ||
        category === 'other' ||
        category === 'server' ||
        totpSecret.trim() !== '';

    return (
        <div className="h-full flex flex-col">
            <div className="flex items-center justify-between mb-6">
                <div className="flex items-center gap-2.5">
                    <Button
                        variant="ghost"
                        size="icon"
                        onClick={onBack}
                        className="h-7 w-7 text-muted-foreground hover:text-foreground -ml-1"
                    >
                        <ArrowLeft className="h-4 w-4" />
                    </Button>
                    <h2 className="text-[20px] font-semibold tracking-tight">
                        {t.dashboard.header_new}
                    </h2>
                </div>
                <Button size="sm" onClick={handleSubmit} disabled={loading || !title}>
                    {loading ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin mr-1.5" />
                    ) : (
                        <Save className="h-3.5 w-3.5 mr-1.5" />
                    )}
                    {loading ? t.create.button_saving : t.create.button_save}
                </Button>
            </div>

            <div className="flex-1 overflow-auto">
                <Panel title={t.create.section_organization}>
                    {projects.length > 0 && (
                        <Field label={t.create.label_project}>
                            <select
                                value={projectId}
                                onChange={(e) => setProjectId(e.target.value)}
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
                    <Field label={t.create.label_category}>
                        <CategorySelector value={category} onChange={handleCategoryChange} />
                    </Field>
                    <Field label={t.create.label_tags}>
                        <TagInput
                            value={tags}
                            onChange={setTags}
                            suggestions={existingTags}
                            placeholder={t.create.placeholder_tags}
                        />
                    </Field>
                </Panel>

                <Panel title={t.detail.section_credentials}>
                    <Field label={t.create.label_title} required>
                        <Input
                            value={title}
                            onChange={(e) => setTitle(e.target.value)}
                            placeholder={t.create.placeholder_title}
                            required
                            className="h-8 text-[14px] font-medium"
                            autoFocus
                        />
                    </Field>
                    <Field label={t.create.label_username}>
                        <Input
                            value={username}
                            onChange={(e) => setUsername(e.target.value)}
                            placeholder={t.create.placeholder_username}
                            className="h-8"
                        />
                    </Field>
                    <Field label={t.create.label_password}>
                        <div className="space-y-1.5">
                            <div className="flex gap-1.5 relative">
                                <div className="relative flex-1">
                                    <Input
                                        type="text"
                                        value={password}
                                        onChange={(e) => setPassword(e.target.value)}
                                        placeholder="••••••••"
                                        className={cn('h-8 font-mono', capsLock && 'pr-8')}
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
                                    type="button"
                                    variant="outline"
                                    size="icon"
                                    className={cn('h-8 w-8 shrink-0', showGenerator && 'bg-accent')}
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
                                                        setPassword(pwd);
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
                                    const strength = checkPasswordStrength(password);
                                    let color = 'bg-border';
                                    if (password.length > 0) {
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
                    </Field>
                    {showWebsite && (
                        <Field label={t.create.label_website}>
                            <Input
                                value={url}
                                onChange={(e) => setUrl(e.target.value)}
                                placeholder={t.create.placeholder_website}
                                className="h-8"
                            />
                        </Field>
                    )}
                </Panel>

                {category === 'server' && (
                    <Panel title={t.create.section_server}>
                        <Field label={t.create.label_host}>
                            <Input
                                value={host}
                                onChange={(e) => setHost(e.target.value)}
                                placeholder={t.create.placeholder_host}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.create.label_port}>
                            <Input
                                value={port}
                                onChange={(e) => setPort(e.target.value)}
                                placeholder={t.create.placeholder_port}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.create.label_ssh_key} align="start">
                            <textarea
                                className="w-full bg-transparent font-mono text-[12px] min-h-[96px] resize-y leading-relaxed focus-visible:outline-none"
                                value={sshPrivateKey}
                                onChange={(e) => setSshPrivateKey(e.target.value)}
                                placeholder={t.create.placeholder_ssh_key}
                                spellCheck={false}
                            />
                        </Field>
                    </Panel>
                )}

                {category === 'database' && (
                    <Panel title={t.create.section_database}>
                        <Field label={t.create.label_db_engine}>
                            <select
                                value={dbEngine}
                                onChange={(e) => handleDbEngineChange(e.target.value)}
                                className="h-8 w-full rounded-md border border-input bg-transparent px-2 text-[13px] focus-visible:outline-none focus-visible:ring-1.5 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
                            >
                                {DB_ENGINES.map((engine) => (
                                    <option key={engine.id} value={engine.id}>
                                        {engine.label}
                                    </option>
                                ))}
                            </select>
                        </Field>
                        <Field label={t.create.label_host}>
                            <Input
                                value={host}
                                onChange={(e) => setHost(e.target.value)}
                                placeholder={t.create.placeholder_host}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.create.label_port}>
                            <Input
                                value={port}
                                onChange={(e) => setPort(e.target.value)}
                                placeholder={t.create.placeholder_port}
                                className="h-8 font-mono"
                            />
                        </Field>
                        <Field label={t.create.label_db_name}>
                            <Input
                                value={dbName}
                                onChange={(e) => setDbName(e.target.value)}
                                placeholder={t.create.placeholder_db_name}
                                className="h-8 font-mono"
                            />
                        </Field>
                    </Panel>
                )}

                {showTotp && (
                    <Panel title={t.detail.section_2fa}>
                        <Field label={t.create.label_totp}>
                            <Input
                                value={totpSecret}
                                onChange={(e) =>
                                    setTotpSecret(e.target.value.replace(/\s/g, '').toUpperCase())
                                }
                                placeholder={t.create.placeholder_totp}
                                className="h-8 font-mono tracking-widest placeholder:tracking-normal placeholder:font-sans"
                            />
                        </Field>
                    </Panel>
                )}

                <Panel title={t.detail.section_notes}>
                    <div className="px-4 py-3">
                        <textarea
                            className="w-full bg-transparent text-[13.5px] focus-visible:outline-none resize-y min-h-[100px] leading-relaxed"
                            value={notes}
                            onChange={(e) => setNotes(e.target.value)}
                            placeholder={t.create.placeholder_notes}
                        />
                    </div>
                </Panel>

                {error && (
                    <div className="mt-4 p-3 bg-destructive/10 text-destructive rounded-md text-[13px] border border-destructive/20">
                        {error}
                    </div>
                )}
            </div>
        </div>
    );
}
