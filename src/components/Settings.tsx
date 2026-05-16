import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import { Loader2, Lock, Upload, Download, Check, X, Trash2, FolderOpen } from "lucide-react";
import { cn } from "@/lib/utils";
import { save, open } from '@tauri-apps/plugin-dialog';
import { writeTextFile } from '@tauri-apps/plugin-fs';
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

interface BackupInfo {
    filename: string;
    size: number;
    modified: string;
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

function Section({ title, children }: { title: string; children: React.ReactNode }) {
    return (
        <div className="mb-8">
            <h3 className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground mb-2 px-3">
                {title}
            </h3>
            <div className="border border-border rounded-md bg-card row-divider">
                {children}
            </div>
        </div>
    );
}

function Row({ label, hint, children }: { label: string; hint?: string; children?: React.ReactNode }) {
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

export default function Settings() {
    const language = useAppStore((state) => state.language);
    const setLanguage = useAppStore((state) => state.setLanguage);
    const autoLockDuration = useAppStore((state) => state.autoLockDuration);
    const setAutoLockDuration = useAppStore((state) => state.setAutoLockDuration);
    const clipboardClearDuration = useAppStore((state) => state.clipboardClearDuration);
    const setClipboardClearDuration = useAppStore((state) => state.setClipboardClearDuration);
    const autoBackupInterval = useAppStore((state) => state.autoBackupInterval);
    const setAutoBackupInterval = useAppStore((state) => state.setAutoBackupInterval);
    const t = translations[language];

    const [processing, setProcessing] = useState(false);
    const [showChangePassword, setShowChangePassword] = useState(false);
    const [changePwdForm, setChangePwdForm] = useState({ old: "", new: "", confirm: "" });
    const [changePwdError, setChangePwdError] = useState("");
    const [backupList, setBackupList] = useState<BackupInfo[]>([]);
    const [importPreview, setImportPreview] = useState<{ path: string; preview: ImportPreview } | null>(null);

    useEffect(() => {
        invoke<BackupInfo[]>("list_backups").then(setBackupList).catch(console.error);
    }, []);

    const handleChangePassword = async () => {
        if (changePwdForm.new !== changePwdForm.confirm) {
            setChangePwdError("New passwords do not match");
            return;
        }
        setProcessing(true);
        setChangePwdError("");
        try {
            await invoke("change_master_password", {
                oldPassword: changePwdForm.old,
                newPassword: changePwdForm.new
            });
            toast.success(t.settings.password_changed);
            setShowChangePassword(false);
            setChangePwdForm({ old: "", new: "", confirm: "" });
        } catch (e) {
            setChangePwdError(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const handleExport = async () => {
        setProcessing(true);
        try {
            const csvData = await invoke<string>("export_entries");
            const filePath = await save({
                defaultPath: t.settings.export_filename,
                filters: [{ name: 'CSV', extensions: ['csv'] }]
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
                filters: [{ name: 'CSV', extensions: ['csv'] }]
            });
            if (filePath) {
                // Send the path; backend reads the file and parses. Avoids the
                // double IPC copy of a potentially-large CSV.
                const preview = await invoke<ImportPreview>("preview_import_csv", { path: filePath });
                setImportPreview({ path: filePath, preview });
            }
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const handleConfirmImport = async () => {
        if (!importPreview) return;
        setProcessing(true);
        try {
            const count = await invoke<number>("import_csv", { path: importPreview.path });
            toast.success(t.settings.import_success.replace("{count}", count.toString()));
            setImportPreview(null);
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    const handleBackupNow = async () => {
        setProcessing(true);
        try {
            await invoke("create_backup");
            toast.success(t.settings.backup_success);
            const list = await invoke<BackupInfo[]>("list_backups");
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
                            className={cn("px-3 h-7 text-[12px]", language === "en" ? "bg-foreground text-background" : "text-muted-foreground hover:text-foreground")}
                            onClick={() => setLanguage("en")}
                        >English</button>
                        <button
                            className={cn("px-3 h-7 text-[12px] border-l border-border", language === "zh" ? "bg-foreground text-background" : "text-muted-foreground hover:text-foreground")}
                            onClick={() => setLanguage("zh")}
                        >中文</button>
                    </div>
                </Row>
            </Section>

            <Section title={t.settings.section_security}>
                <Row label={t.settings.auto_lock} hint="Automatically lock after inactivity">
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
                    <Button variant="outline" size="sm" className="h-7 px-3 text-[12px]" onClick={() => setShowChangePassword(true)}>
                        <Lock className="h-3 w-3 mr-1.5" />
                        {t.settings.change_password}
                    </Button>
                </Row>
            </Section>

            <Section title={t.settings.section_data}>
                <Row label={t.settings.import_csv} hint={t.settings.import_csv_hint}>
                    <Button variant="outline" size="sm" className="h-7 px-3 text-[12px]" onClick={handleImport} disabled={processing}>
                        <Upload className="h-3 w-3 mr-1.5" /> Import
                    </Button>
                </Row>
                <Row label={t.settings.export_csv} hint={t.settings.export_csv_hint}>
                    <Button variant="outline" size="sm" className="h-7 px-3 text-[12px]" onClick={handleExport} disabled={processing}>
                        <Download className="h-3 w-3 mr-1.5" /> Export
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
                    <Button variant="outline" size="sm" className="h-7 px-3 text-[12px]" onClick={handleBackupNow} disabled={processing}>
                        {processing ? <Loader2 className="h-3 w-3 animate-spin mr-1.5" /> : <Upload className="h-3 w-3 mr-1.5" />}
                        {t.settings.backup_now}
                    </Button>
                </Row>
                <div className="px-4 py-3">
                    <div className="flex items-center justify-between mb-2">
                        <div className="text-[12px] text-muted-foreground">{t.settings.backup_list}</div>
                        <button
                            type="button"
                            className="text-[11px] text-muted-foreground hover:text-foreground inline-flex items-center gap-1 transition-colors"
                            onClick={async () => {
                                try { await invoke("open_backup_dir"); }
                                catch (e) { toast.error(String(e)); }
                            }}
                        >
                            <FolderOpen className="h-3 w-3" />
                            {t.settings.backup_show_in_finder}
                        </button>
                    </div>
                    {backupList.length === 0 ? (
                        <div className="text-[12px] text-muted-foreground/60 py-3 text-center">{t.settings.no_backups}</div>
                    ) : (
                        <div className="space-y-1 max-h-56 overflow-y-auto">
                            {backupList.map((backup) => (
                                <div key={backup.filename} className="flex items-center justify-between gap-3 py-1.5 group">
                                    <div className="min-w-0 flex-1">
                                        <div className="text-[12px] font-mono truncate text-foreground">{backup.filename}</div>
                                        <div className="text-[11px] text-muted-foreground">{backup.modified} · {(backup.size / 1024).toFixed(1)} KB</div>
                                    </div>
                                    <div className="flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity">
                                        <Button
                                            variant="ghost"
                                            size="sm"
                                            className="h-6 px-2 text-[11px]"
                                            onClick={async () => {
                                                if (confirm(t.settings.backup_restore_confirm)) {
                                                    try {
                                                        await invoke("restore_backup", { filename: backup.filename });
                                                        toast.success(t.settings.backup_restore_success);
                                                    } catch (e) {
                                                        toast.error(String(e));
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
                                                        await invoke("delete_backup", { filename: backup.filename });
                                                        toast.success(t.settings.backup_delete_success);
                                                        const list = await invoke<BackupInfo[]>("list_backups");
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
                            <h3 className="text-[14px] font-semibold">{t.settings.change_password}</h3>
                            <Button variant="ghost" size="icon" className="h-6 w-6 text-muted-foreground" onClick={() => setShowChangePassword(false)}>
                                <X className="h-3.5 w-3.5" />
                            </Button>
                        </div>
                        <div className="space-y-3">
                            <div>
                                <label className="text-[11px] text-muted-foreground block mb-1">{t.settings.old_password}</label>
                                <Input type="password" value={changePwdForm.old} onChange={(e) => setChangePwdForm({ ...changePwdForm, old: e.target.value })} className="h-8" />
                            </div>
                            <div>
                                <label className="text-[11px] text-muted-foreground block mb-1">{t.settings.new_password}</label>
                                <Input type="password" value={changePwdForm.new} onChange={(e) => setChangePwdForm({ ...changePwdForm, new: e.target.value })} className="h-8" />
                            </div>
                            <div>
                                <label className="text-[11px] text-muted-foreground block mb-1">{t.settings.confirm_password}</label>
                                <Input type="password" value={changePwdForm.confirm} onChange={(e) => setChangePwdForm({ ...changePwdForm, confirm: e.target.value })} className="h-8" />
                            </div>
                            {changePwdError && <p className="text-[12px] text-destructive">{changePwdError}</p>}
                            <div className="flex justify-end gap-1.5 pt-1">
                                <Button variant="ghost" size="sm" onClick={() => setShowChangePassword(false)}>{t.detail.button_cancel}</Button>
                                <Button size="sm" onClick={handleChangePassword} disabled={processing}>
                                    {processing ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <><Check className="h-3.5 w-3.5 mr-1.5" />{t.create.button_save}</>}
                                </Button>
                            </div>
                        </div>
                    </div>
                </div>
            )}

            {importPreview && (
                <div
                    className="fixed inset-0 z-50 bg-background/80 flex items-center justify-center p-4"
                    onClick={() => !processing && setImportPreview(null)}
                >
                    <div
                        className="bg-card border border-border rounded-lg w-full max-w-lg flex flex-col max-h-[80vh]"
                        onClick={(e) => e.stopPropagation()}
                    >
                        <div className="flex items-center justify-between px-5 py-4 border-b border-border shrink-0">
                            <div>
                                <h3 className="text-[14px] font-semibold">{t.settings.import_preview_title}</h3>
                                <p className="text-[11.5px] text-muted-foreground mt-0.5">
                                    {t.settings.import_preview_summary
                                        .replace("{valid}", importPreview.preview.valid.length.toString())
                                        .replace("{errors}", importPreview.preview.errors.length.toString())}
                                </p>
                            </div>
                            <Button variant="ghost" size="icon" className="h-7 w-7 text-muted-foreground" onClick={() => !processing && setImportPreview(null)}>
                                <X className="h-3.5 w-3.5" />
                            </Button>
                        </div>

                        <div className="flex-1 overflow-y-auto px-5 py-3 space-y-4">
                            {importPreview.preview.errors.length > 0 && (
                                <div>
                                    <div className="text-[11px] font-medium uppercase tracking-wider text-destructive mb-1.5">
                                        {t.settings.import_preview_errors} · {importPreview.preview.errors.length}
                                    </div>
                                    <div className="space-y-0.5 border border-destructive/20 rounded-md bg-destructive/5 p-2">
                                        {importPreview.preview.errors.map((err) => (
                                            <div key={err.row} className="text-[12px] flex gap-2">
                                                <span className="text-destructive font-mono shrink-0">L{err.row}</span>
                                                <span className="text-foreground/80">{err.message}</span>
                                            </div>
                                        ))}
                                    </div>
                                </div>
                            )}

                            {importPreview.preview.valid.length > 0 ? (
                                <div>
                                    <div className="text-[11px] font-medium uppercase tracking-wider text-muted-foreground mb-1.5">
                                        {t.settings.import_preview_valid} · {importPreview.preview.valid.length}
                                    </div>
                                    <div className="border border-border rounded-md divide-y divide-border">
                                        {importPreview.preview.valid.map((item, i) => (
                                            <div key={i} className="px-3 py-2 flex items-baseline justify-between gap-3">
                                                <div className="min-w-0 flex-1">
                                                    <div className="text-[13px] truncate text-foreground">{item.title}</div>
                                                    {(item.username || item.url) && (
                                                        <div className="text-[11.5px] text-muted-foreground truncate">
                                                            {item.username || item.url}
                                                        </div>
                                                    )}
                                                </div>
                                                {item.hasTotp && (
                                                    <span className="text-[10px] text-brand bg-brand-soft rounded px-1.5 py-0.5 shrink-0 font-mono">2FA</span>
                                                )}
                                            </div>
                                        ))}
                                    </div>
                                </div>
                            ) : (
                                <div className="text-[12px] text-muted-foreground text-center py-4">{t.settings.import_preview_empty}</div>
                            )}
                        </div>

                        <div className="flex justify-end gap-1.5 px-5 py-3 border-t border-border shrink-0">
                            <Button variant="ghost" size="sm" disabled={processing} onClick={() => setImportPreview(null)}>
                                {t.detail.button_cancel}
                            </Button>
                            <Button
                                size="sm"
                                disabled={processing || importPreview.preview.valid.length === 0}
                                onClick={handleConfirmImport}
                            >
                                {processing ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : (
                                    <>
                                        <Upload className="h-3.5 w-3.5 mr-1.5" />
                                        {t.settings.import_preview_confirm.replace("{count}", importPreview.preview.valid.length.toString())}
                                    </>
                                )}
                            </Button>
                        </div>
                    </div>
                </div>
            )}

            <div className="text-center text-[11px] text-muted-foreground/50 pt-8 font-mono">
                Glyph v0.1.0
            </div>
        </div>
    );
}
