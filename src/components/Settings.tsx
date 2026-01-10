import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import { Languages, Check, Database, Upload, Download, Loader2, Lock, Shield } from "lucide-react";
import { cn } from "@/lib/utils";
import { save, open } from '@tauri-apps/plugin-dialog';
import { writeTextFile, readTextFile } from '@tauri-apps/plugin-fs';
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { motion, AnimatePresence } from "framer-motion";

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
            }
        } catch (e) {
            toast.error(String(e));
        } finally {
            setProcessing(false);
        }
    };

    return (
        <motion.div 
            initial={{ opacity: 0, scale: 0.95 }}
            animate={{ opacity: 1, scale: 1 }}
            className="max-w-2xl mx-auto space-y-8 pb-12"
        >
            <div className="bg-card/50 backdrop-blur-md rounded-2xl border border-border/50 shadow-sm overflow-hidden">
                <div className="px-6 py-4 border-b border-border/40 bg-secondary/20">
                    <h3 className="font-bold flex items-center text-sm uppercase tracking-wider text-muted-foreground/80">
                        <Languages className="mr-2 h-4 w-4" />
                        {t.settings.section_general}
                    </h3>
                </div>

                <div className="p-2 grid grid-cols-2 gap-2">
                    {languages.map((lang) => (
                        <div
                            key={lang.code}
                            className={cn(
                                "flex items-center justify-between px-4 py-3 cursor-pointer transition-all rounded-xl border border-transparent",
                                language === lang.code
                                    ? "bg-primary/10 border-primary/20 shadow-sm"
                                    : "hover:bg-secondary/40 hover:border-border/30"
                            )}
                            onClick={() => setLanguage(lang.code)}
                        >
                            <div className="flex flex-col">
                                <span className={cn(
                                    "text-sm font-semibold",
                                    language === lang.code ? "text-primary" : "text-foreground"
                                )}>
                                    {lang.native}
                                </span>
                                <span className="text-xs text-muted-foreground">{lang.label}</span>
                            </div>
                            {language === lang.code && (
                                <div className="bg-primary text-primary-foreground rounded-full p-0.5">
                                    <Check className="h-3 w-3" />
                                </div>
                            )}
                        </div>
                    ))}
                </div>
            </div>

            <div className="bg-card/50 backdrop-blur-md rounded-2xl border border-border/50 shadow-sm overflow-hidden">
                <div className="px-6 py-4 border-b border-border/40 bg-secondary/20">
                    <h3 className="font-bold flex items-center text-sm uppercase tracking-wider text-muted-foreground/80">
                        <Database className="mr-2 h-4 w-4" />
                        {t.settings.section_data}
                    </h3>
                </div>
                <div className="p-6 flex gap-4">
                    <Button
                        variant="outline"
                        className="flex-1 h-24 flex flex-col gap-3 hover:bg-primary/5 hover:border-primary/30 hover:text-primary transition-all rounded-xl border-dashed border-2"
                        onClick={handleImport}
                        disabled={processing}
                    >
                        {processing ? <Loader2 className="h-6 w-6 animate-spin" /> : <Upload className="h-6 w-6" />}
                        <div className="flex flex-col items-center">
                            <span className="font-semibold">{t.settings.import_csv}</span>
                            <span className="text-xs text-muted-foreground font-normal">Restore from CSV file</span>
                        </div>
                    </Button>
                    <Button
                        variant="outline"
                        className="flex-1 h-24 flex flex-col gap-3 hover:bg-primary/5 hover:border-primary/30 hover:text-primary transition-all rounded-xl border-dashed border-2"
                        onClick={handleExport}
                        disabled={processing}
                    >
                        {processing ? <Loader2 className="h-6 w-6 animate-spin" /> : <Download className="h-6 w-6" />}
                        <div className="flex flex-col items-center">
                            <span className="font-semibold">{t.settings.export_csv}</span>
                            <span className="text-xs text-muted-foreground font-normal">Backup to CSV file</span>
                        </div>
                    </Button>
                </div>
            </div>

            <div className="bg-card/50 backdrop-blur-md rounded-2xl border border-border/50 shadow-sm overflow-hidden">
                <div className="px-6 py-4 border-b border-border/40 bg-secondary/20">
                    <h3 className="font-bold flex items-center text-sm uppercase tracking-wider text-muted-foreground/80">
                        <Shield className="mr-2 h-4 w-4" />
                        {t.settings.section_security}
                    </h3>
                </div>
                <div className="p-6 space-y-6">
                    <div className="flex items-center justify-between p-4 bg-secondary/20 rounded-xl border border-border/30">
                        <div className="flex flex-col gap-1">
                            <span className="text-sm font-semibold">{t.settings.auto_lock}</span>
                            <span className="text-xs text-muted-foreground">Automatically lock after inactivity</span>
                        </div>
                        <select
                            className="bg-background border border-border/50 rounded-lg px-3 py-2 text-sm outline-none focus:ring-2 focus:ring-primary/50 cursor-pointer hover:border-primary/30 transition-colors"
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

                    <Button 
                        variant="outline" 
                        className="w-full justify-start h-12 text-red-500 hover:text-red-600 hover:bg-red-50 dark:hover:bg-red-950/20 border-red-200 dark:border-red-900/30 rounded-xl px-4" 
                        onClick={() => setShowChangePassword(true)}
                    >
                        <div className="bg-red-100 dark:bg-red-900/30 p-1.5 rounded-lg mr-3">
                            <Lock className="h-4 w-4" />
                        </div>
                        {t.settings.change_password}
                    </Button>
                </div>
            </div>

            <div className="bg-card/50 backdrop-blur-md rounded-2xl border border-border/50 shadow-sm overflow-hidden">
                <div className="px-6 py-4 border-b border-border/40 bg-secondary/20">
                    <h3 className="font-bold flex items-center text-sm uppercase tracking-wider text-muted-foreground/80">
                        <Database className="mr-2 h-4 w-4" />
                        {t.settings.section_backup}
                    </h3>
                </div>
                <div className="p-6 space-y-6">
                    <Button
                        className="w-full h-12 flex items-center justify-center gap-2 rounded-xl shadow-md bg-gradient-to-r from-primary to-blue-600 hover:from-primary/90 hover:to-blue-600/90 transition-all"
                        onClick={async () => {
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
                        }}
                        disabled={processing}
                    >
                        {processing ? <Loader2 className="h-5 w-5 animate-spin" /> : <Upload className="h-5 w-5" />}
                        {t.settings.backup_now}
                    </Button>

                    <div className="border-t border-border/40 pt-4">
                        <h4 className="text-xs font-bold text-muted-foreground uppercase tracking-wider mb-4 pl-1">{t.settings.backup_list}</h4>
                        {backupList.length === 0 ? (
                            <div className="flex flex-col items-center justify-center py-8 text-muted-foreground bg-secondary/10 rounded-xl border border-dashed border-border/50">
                                <Database className="h-8 w-8 mb-2 opacity-20" />
                                <p className="text-sm opacity-60">{t.settings.no_backups}</p>
                            </div>
                        ) : (
                            <div className="space-y-2 max-h-60 overflow-y-auto pr-1 custom-scrollbar">
                                {backupList.map((backup) => (
                                    <div key={backup.filename} className="flex items-center justify-between bg-card hover:bg-accent/30 border border-border/40 hover:border-primary/20 rounded-xl px-4 py-3 transition-all">
                                        <div className="flex flex-col gap-0.5">
                                            <span className="text-xs font-mono font-medium text-foreground">{backup.filename}</span>
                                            <span className="text-[10px] text-muted-foreground">{backup.modified} • {(backup.size / 1024).toFixed(1)} KB</span>
                                        </div>
                                        <Button
                                            variant="ghost"
                                            size="sm"
                                            className="text-xs h-8 px-3 text-primary hover:bg-primary/10 rounded-lg font-medium"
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

            <AnimatePresence>
                {showChangePassword && (
                    <motion.div 
                        initial={{ opacity: 0 }}
                        animate={{ opacity: 1 }}
                        exit={{ opacity: 0 }}
                        className="fixed inset-0 z-50 bg-background/80 backdrop-blur-sm flex items-center justify-center p-4"
                        onClick={() => setShowChangePassword(false)}
                    >
                        <motion.div 
                            initial={{ scale: 0.95, y: 10 }}
                            animate={{ scale: 1, y: 0 }}
                            exit={{ scale: 0.95, y: 10 }}
                            className="bg-card border border-border rounded-2xl shadow-2xl w-full max-w-md p-6 space-y-6" 
                            onClick={(e) => e.stopPropagation()}
                        >
                            <h3 className="text-lg font-bold flex items-center gap-2">
                                <div className="bg-primary/10 p-2 rounded-lg text-primary">
                                    <Lock className="h-5 w-5" />
                                </div>
                                {t.settings.change_password}
                            </h3>
                            <div className="space-y-4">
                                <div className="space-y-2">
                                    <label className="text-xs font-bold text-muted-foreground uppercase tracking-wider">{t.settings.old_password}</label>
                                    <Input
                                        type="password"
                                        value={changePwdForm.old}
                                        onChange={(e) => setChangePwdForm({ ...changePwdForm, old: e.target.value })}
                                        className="bg-secondary/30 rounded-lg h-10"
                                    />
                                </div>
                                <div className="space-y-2">
                                    <label className="text-xs font-bold text-muted-foreground uppercase tracking-wider">{t.settings.new_password}</label>
                                    <Input
                                        type="password"
                                        value={changePwdForm.new}
                                        onChange={(e) => setChangePwdForm({ ...changePwdForm, new: e.target.value })}
                                        className="bg-secondary/30 rounded-lg h-10"
                                    />
                                </div>
                                <div className="space-y-2">
                                    <label className="text-xs font-bold text-muted-foreground uppercase tracking-wider">{t.settings.confirm_password}</label>
                                    <Input
                                        type="password"
                                        value={changePwdForm.confirm}
                                        onChange={(e) => setChangePwdForm({ ...changePwdForm, confirm: e.target.value })}
                                        className="bg-secondary/30 rounded-lg h-10"
                                    />
                                </div>
                                {changePwdError && <p className="text-sm text-destructive font-medium bg-destructive/10 p-2 rounded-lg text-center">{changePwdError}</p>}
                                <div className="flex justify-end gap-2 pt-2">
                                    <Button variant="ghost" onClick={() => setShowChangePassword(false)} className="rounded-lg">{t.detail.button_cancel}</Button>
                                    <Button onClick={handleChangePassword} disabled={processing} className="rounded-lg">
                                        {processing ? <Loader2 className="h-4 w-4 animate-spin" /> : t.create.button_save}
                                    </Button>
                                </div>
                            </div>
                        </motion.div>
                    </motion.div>
                )}
            </AnimatePresence>

            <div className="text-center text-xs text-muted-foreground/40 pt-8 pb-4">
                <span className="font-mono">RustVault v0.1.0-alpha</span>
            </div>
        </motion.div>
    );
}
