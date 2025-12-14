import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import { Languages, Check, Database, Upload, Download, Loader2, Lock } from "lucide-react";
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

export default function Settings() {
    const language = useAppStore((state) => state.language);
    const setLanguage = useAppStore((state) => state.setLanguage);
    const t = translations[language];

    const [processing, setProcessing] = useState(false);
    const [showChangePassword, setShowChangePassword] = useState(false);
    const [changePwdForm, setChangePwdForm] = useState({ old: "", new: "", confirm: "" });
    const [changePwdError, setChangePwdError] = useState("");
    const [backupList, setBackupList] = useState<BackupInfo[]>([]);

    // Load backup list on mount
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



    const languages = [
        { code: 'en', label: 'English', native: 'English' },
        { code: 'zh', label: 'Chinese', native: '中文' }
    ] as const;

    const handleExport = async () => {
        setProcessing(true);
        try {
            const csvData = await invoke<string>("export_entries");

            const filePath = await save({
                defaultPath: t.settings.export_filename,
                filters: [{
                    name: 'CSV',
                    extensions: ['csv']
                }]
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
                filters: [{
                    name: 'CSV',
                    extensions: ['csv']
                }]
            });

            if (filePath) {
                const csvData = await readTextFile(filePath);
                const count = await invoke<number>("import_entries", { csvData });

                toast.success(t.settings.import_success.replace("{count}", count.toString()));
                // Refresh entries if we are in list view? 
                // We should probably trigger a refresh globally or just re-fetch here to be safe if caching is used.
                // For now, next time user goes to list it will fetch.
            }
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    return (
        <div className="max-w-2xl mx-auto space-y-6">
            {/* General Settings */}
            <div className="bg-card/50 backdrop-blur-md rounded-xl border border-border/50 shadow-sm overflow-hidden">
                <div className="p-4 border-b border-border/40">
                    <h3 className="font-semibold flex items-center text-sm uppercase tracking-wider text-muted-foreground">
                        <Languages className="mr-2 h-4 w-4" />
                        {t.settings.section_general}
                    </h3>
                </div>

                <div className="p-1">
                    {languages.map((lang) => (
                        <div
                            key={lang.code}
                            className={cn(
                                "flex items-center justify-between px-4 py-3 cursor-pointer transition-colors rounded-lg mx-1 my-1",
                                language === lang.code
                                    ? "bg-primary/10"
                                    : "hover:bg-secondary/40"
                            )}
                            onClick={() => setLanguage(lang.code)}
                        >
                            <div className="flex flex-col">
                                <span className={cn(
                                    "text-sm font-medium",
                                    language === lang.code ? "text-primary" : "text-foreground"
                                )}>
                                    {lang.native}
                                </span>
                                <span className="text-xs text-muted-foreground">{lang.label}</span>
                            </div>
                            {language === lang.code && (
                                <Check className="h-4 w-4 text-primary" />
                            )}
                        </div>
                    ))}
                </div>
            </div>

            {/* Data Management */}
            <div className="bg-card/50 backdrop-blur-md rounded-xl border border-border/50 shadow-sm overflow-hidden">
                <div className="p-4 border-b border-border/40">
                    <h3 className="font-semibold flex items-center text-sm uppercase tracking-wider text-muted-foreground">
                        <Database className="mr-2 h-4 w-4" />
                        {t.settings.section_data}
                    </h3>
                </div>
                <div className="p-4 flex gap-4">
                    <Button
                        variant="outline"
                        className="flex-1 h-20 flex flex-col gap-2 hover:bg-primary/5 hover:border-primary/50"
                        onClick={handleImport}
                        disabled={processing}
                    >
                        {processing ? <Loader2 className="h-5 w-5 animate-spin" /> : <Upload className="h-5 w-5" />}
                        {t.settings.import_csv}
                    </Button>
                    <Button
                        variant="outline"
                        className="flex-1 h-20 flex flex-col gap-2 hover:bg-primary/5 hover:border-primary/50"
                        onClick={handleExport}
                        disabled={processing}
                    >
                        {processing ? <Loader2 className="h-5 w-5 animate-spin" /> : <Download className="h-5 w-5" />}
                        {t.settings.export_csv}
                    </Button>
                </div>
            </div>

            {/* Security Settings */}
            <div className="bg-card/50 backdrop-blur-md rounded-xl border border-border/50 shadow-sm overflow-hidden">
                <div className="p-4 border-b border-border/40">
                    <h3 className="font-semibold flex items-center text-sm uppercase tracking-wider text-muted-foreground">
                        <Lock className="mr-2 h-4 w-4" />
                        {t.settings.section_security}
                    </h3>
                </div>
                <div className="p-4">
                    <div className="flex items-center justify-between">
                        <span className="text-sm font-medium">{t.settings.auto_lock}</span>
                        <select
                            className="bg-secondary/50 border border-border rounded-md px-3 py-1.5 text-sm outline-none focus:ring-2 focus:ring-primary/50"
                            value={useAppStore.getState().autoLockDuration}
                            onChange={(e) => useAppStore.getState().setAutoLockDuration(Number(e.target.value))}
                        >
                            <option value={1 * 60 * 1000}>{t.settings.lock_1min}</option>
                            <option value={5 * 60 * 1000}>{t.settings.lock_5min}</option>
                            <option value={15 * 60 * 1000}>{t.settings.lock_15min}</option>
                            <option value={60 * 60 * 1000}>{t.settings.lock_1hour}</option>
                            <option value={0}>{t.settings.lock_never}</option>
                        </select>
                    </div>
                </div>



                <div className="px-4 pb-4">
                    <Button variant="outline" className="w-full justify-start text-red-500 hover:text-red-600 hover:bg-red-50 dark:hover:bg-red-950/20 border-red-200 dark:border-red-900/50" onClick={() => setShowChangePassword(true)}>
                        <Lock className="mr-2 h-4 w-4" />
                        {t.settings.change_password}
                    </Button>
                </div>
            </div>

            {showChangePassword && (
                <div className="fixed inset-0 z-50 bg-background/80 backdrop-blur-sm flex items-center justify-center p-4">
                    <div className="bg-card border border-border rounded-xl shadow-lg w-full max-w-md p-6 space-y-4" onClick={(e) => e.stopPropagation()}>
                        <h3 className="text-lg font-semibold">{t.settings.change_password}</h3>
                        <div className="space-y-4">
                            <div className="space-y-2">
                                <label className="text-xs font-semibold text-muted-foreground uppercase tracking-wider">{t.settings.old_password}</label>
                                <Input
                                    type="password"
                                    value={changePwdForm.old}
                                    onChange={(e) => setChangePwdForm({ ...changePwdForm, old: e.target.value })}
                                />
                            </div>
                            <div className="space-y-2">
                                <label className="text-xs font-semibold text-muted-foreground uppercase tracking-wider">{t.settings.new_password}</label>
                                <Input
                                    type="password"
                                    value={changePwdForm.new}
                                    onChange={(e) => setChangePwdForm({ ...changePwdForm, new: e.target.value })}
                                />
                            </div>
                            <div className="space-y-2">
                                <label className="text-xs font-semibold text-muted-foreground uppercase tracking-wider">{t.settings.confirm_password}</label>
                                <Input
                                    type="password"
                                    value={changePwdForm.confirm}
                                    onChange={(e) => setChangePwdForm({ ...changePwdForm, confirm: e.target.value })}
                                />
                            </div>
                            {changePwdError && <p className="text-sm text-destructive">{changePwdError}</p>}
                            <div className="flex justify-end gap-2 pt-2">
                                <Button variant="ghost" onClick={() => setShowChangePassword(false)}>{t.detail.button_cancel}</Button>
                                <Button onClick={handleChangePassword} disabled={processing}>
                                    {processing ? <Loader2 className="h-4 w-4 animate-spin" /> : t.create.button_save}
                                </Button>
                            </div>
                        </div>
                    </div>
                </div>
            )}



            {/* Backup Settings */}
            <div className="bg-card/50 backdrop-blur-md rounded-xl border border-border/50 shadow-sm overflow-hidden">
                <div className="p-4 border-b border-border/40">
                    <h3 className="font-semibold flex items-center text-sm uppercase tracking-wider text-muted-foreground">
                        <Database className="mr-2 h-4 w-4" />
                        {t.settings.section_backup}
                    </h3>
                </div>
                <div className="p-4 space-y-4">
                    <Button
                        variant="outline"
                        className="w-full h-12 flex items-center justify-center gap-2 hover:bg-primary/5 hover:border-primary/50"
                        onClick={async () => {
                            setProcessing(true);
                            try {
                                await invoke("create_backup");
                                toast.success(t.settings.backup_success);
                                // Refresh backup list
                                const list = await invoke<BackupInfo[]>("list_backups");
                                setBackupList(list);
                            } catch (e) {
                                toast.error(String(e));
                            } finally {
                                setProcessing(false);
                            }
                        }}
                        disabled={processing}
                    >
                        {processing ? <Loader2 className="h-5 w-5 animate-spin" /> : <Upload className="h-5 w-5" />}
                        {t.settings.backup_now}
                    </Button>

                    <div className="border-t border-border/40 pt-4">
                        <h4 className="text-xs font-semibold text-muted-foreground uppercase tracking-wider mb-3">{t.settings.backup_list}</h4>
                        {backupList.length === 0 ? (
                            <p className="text-sm text-muted-foreground text-center py-4">{t.settings.no_backups}</p>
                        ) : (
                            <div className="space-y-2 max-h-48 overflow-y-auto">
                                {backupList.map((backup) => (
                                    <div key={backup.filename} className="flex items-center justify-between bg-secondary/30 rounded-lg px-3 py-2">
                                        <div className="flex flex-col">
                                            <span className="text-xs font-mono text-foreground">{backup.filename}</span>
                                            <span className="text-xs text-muted-foreground">{backup.modified} • {(backup.size / 1024).toFixed(1)} KB</span>
                                        </div>
                                        <Button
                                            variant="ghost"
                                            size="sm"
                                            className="text-xs h-7 px-2 text-muted-foreground hover:text-primary"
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
                                    </div>
                                ))}
                            </div>
                        )}
                    </div>
                </div>
            </div>



            <div className="text-center text-xs text-muted-foreground/50 pt-8">
                RustVault v0.1.0-alpha
            </div>
        </div>
    );
}
