import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import { Loader2, Lock, Upload, Download, Check, X, Trash2, FolderOpen } from "lucide-react";
import { cn } from "@/lib/utils";
import { save, open } from '@tauri-apps/plugin-dialog';
import { writeTextFile, readTextFile } from '@tauri-apps/plugin-fs';
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

interface BackupInfo {
    filename: string;
    size: number;
    modified: string;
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
    const t = translations[language];

    const [processing, setProcessing] = useState(false);
    const [showChangePassword, setShowChangePassword] = useState(false);
    const [changePwdForm, setChangePwdForm] = useState({ old: "", new: "", confirm: "" });
    const [changePwdError, setChangePwdError] = useState("");
    const [backupList, setBackupList] = useState<BackupInfo[]>([]);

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
                const csvData = await readTextFile(filePath);
                const count = await invoke<number>("import_entries", { csvData });
                toast.success(t.settings.import_success.replace("{count}", count.toString()));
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

            <div className="text-center text-[11px] text-muted-foreground/50 pt-8 font-mono">
                Glyph v0.1.0
            </div>
        </div>
    );
}
