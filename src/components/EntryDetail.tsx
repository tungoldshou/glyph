import { useEffect, useState, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ArrowLeft, Copy, Eye, EyeOff, Trash2, Loader2, Edit3, Save, X, Wand2, Star, RotateCcw, ExternalLink } from "lucide-react";
import { motion } from "framer-motion";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import * as OTPAuth from "otpauth";
import { toast } from "sonner";
import PasswordGenerator from "./PasswordGenerator";
import { checkPasswordStrength } from "@/lib/password";
import CategorySelector, { CATEGORIES } from "./CategorySelector";
import { cn } from "@/lib/utils";
import { createPortal } from "react-dom";

interface EntryDetailProps {
    id: string;
    onBack: () => void;
    onDelete: () => void;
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
    is_favorite: boolean;
    deleted_at: string | null;
    updated_at: string;
}

export default function EntryDetail({ id, onBack, onDelete }: EntryDetailProps) {
    const [data, setData] = useState<DetailData | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState("");
    const [showPassword, setShowPassword] = useState(false);
    const [deleteConfirm, setDeleteConfirm] = useState(false);

    const [isEditing, setIsEditing] = useState(false);
    const [editForm, setEditForm] = useState({
        title: "",
        username: "",
        password: "",
        url: "",
        notes: "",
        totpSecret: "",
        category: "login",
        isFavorite: false
    });
    const [saving, setSaving] = useState(false);
    const [showGenerator, setShowGenerator] = useState(false);
    const generatorBtnRef = useRef<HTMLButtonElement>(null);
    const [generatorPos, setGeneratorPos] = useState({ top: 0, right: 0 });

    const toggleGenerator = () => {
        if (!showGenerator && generatorBtnRef.current) {
            const rect = generatorBtnRef.current.getBoundingClientRect();
            setGeneratorPos({
                top: rect.bottom + 8,
                right: window.innerWidth - rect.right,
            });
        }
        setShowGenerator(!showGenerator);
    };

    const [totpCode, setTotpCode] = useState("");
    const [totpProgress, setTotpProgress] = useState(0);

    const language = useAppStore((state) => state.language);
    const clipboardClearDuration = useAppStore((state) => state.clipboardClearDuration);
    const t = translations[language];

    const fetchDetail = useCallback(async () => {
        try {
            const res = await invoke<DetailData>("get_entry", { id });
            setData(res);
            setEditForm({
                title: res.title,
                username: res.username || "",
                password: res.password_decrypted,
                url: res.url || "",
                notes: res.notes_decrypted || "",
                totpSecret: res.totp_secret_decrypted || "",
                category: res.category || "login",
                isFavorite: res.is_favorite
            });
        } catch (e) {
            setError(String(e));
        } finally {
            setLoading(false);
        }
    }, [id]);

    useEffect(() => {
        fetchDetail();
    }, [fetchDetail]);

    useEffect(() => {
        if (!data?.totp_secret_decrypted) return;

        const updateTOTP = () => {
            try {
                const secret = data.totp_secret_decrypted!.replace(/\s/g, '').toUpperCase();
                const totp = new OTPAuth.TOTP({
                    algorithm: 'SHA1',
                    digits: 6,
                    period: 30,
                    secret: OTPAuth.Secret.fromBase32(secret)
                });

                const code = totp.generate();
                setTotpCode(code);

                const period = 30;
                const progress = ((Date.now() / 1000) % period) / period;
                setTotpProgress(1 - progress);
            } catch (err) {
                console.error("TOTP Error", err);
                setTotpCode("INVALID");
            }
        };

        updateTOTP();
        const interval = setInterval(updateTOTP, 1000);
        return () => clearInterval(interval);
    }, [data?.totp_secret_decrypted]);

    const copyToClipboard = async (text: string) => {
        try {
            await writeText(text);
            toast.success(t.detail.toast_copied, {
                duration: 2000,
                icon: <Copy className="h-4 w-4" />,
            });

            setTimeout(async () => {
                try {
                    await writeText("");
                    toast.info(t.detail.toast_clipboard_cleared, {
                        duration: 3000,
                        icon: <Trash2 className="h-4 w-4" />,
                    });
                } catch {
                }
            }, clipboardClearDuration);
        } catch (err) {
            console.error('Failed to copy to clipboard', err);
            toast.error('Failed to copy');
        }
    };

    const handleDelete = async () => {
        try {
            if (data?.deleted_at) {
                await invoke("permanent_delete_entry", { id });
            } else {
                await invoke("delete_entry", { id });
            }
            onDelete();
        } catch (e) {
            setError(String(e));
        }
    };

    const handleRestore = async () => {
        try {
            await invoke("restore_entry", { id });
            fetchDetail();
            onDelete();
        } catch (e) {
            setError(String(e));
        }
    };

    const handleSave = async () => {
        setSaving(true);
        try {
            await invoke("update_entry", {
                id,
                title: editForm.title,
                username: editForm.username || null,
                passwordClear: editForm.password,
                notesClear: editForm.notes || null,
                totpSecretClear: editForm.totpSecret || null,
                url: editForm.url || null,
                category: editForm.category,
                isFavorite: editForm.isFavorite
            });
            setIsEditing(false);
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
        setEditForm({ ...editForm, isFavorite: newVal });
        try {
            await invoke("toggle_favorite", { id, is_favorite: newVal });
        } catch (e) {
            console.error(e);
            setData({ ...data, is_favorite: !newVal });
        }
    }

    if (loading) return <div className="flex justify-center items-center h-full"><Loader2 className="animate-spin text-primary" /></div>;
    if (error) return <div className="text-destructive p-8 text-center bg-destructive/10 rounded-xl m-4">Error: {error}</div>;
    if (!data) return null;

    const isTrash = !!data.deleted_at;

    return (
        <motion.div 
            initial={{ opacity: 0, scale: 0.95 }}
            animate={{ opacity: 1, scale: 1 }}
            className="h-full flex flex-col relative"
        >
            {isTrash && (
                <div className="bg-destructive/10 text-destructive text-sm py-2 text-center font-medium border-b border-destructive/20 animate-fade-in">
                    {t.detail.trash_warning}
                </div>
            )}
            
            <div className="flex items-center justify-between mb-6 pt-2 px-2">
                <div className="flex items-center gap-3">
                    <Button variant="ghost" size="sm" onClick={onBack} className="gap-1.5 text-muted-foreground hover:text-foreground pl-1 pr-3 rounded-full hover:bg-secondary/80">
                        <ArrowLeft className="h-4 w-4" />
                        <span className="font-medium">{t.common?.back || "Back"}</span>
                    </Button>

                    {!isEditing && (
                        <div className="flex items-center gap-3 ml-2">
                            <div className="h-10 w-10 rounded-xl bg-gradient-to-br from-primary/20 to-primary/5 flex items-center justify-center text-primary shadow-sm ring-1 ring-inset ring-black/5 dark:ring-white/10">
                                {(() => {
                                    const cat = CATEGORIES.find(c => c.id === (data.category || 'login'));
                                    const Icon = cat ? cat.icon : CATEGORIES[0].icon;
                                    return <Icon className="h-5 w-5" />;
                                })()}
                            </div>
                            <div className="flex flex-col">
                                <div className="flex items-center gap-2">
                                    <h2 className="text-xl font-bold tracking-tight text-foreground">{data.title}</h2>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        className={cn("h-6 w-6 text-muted-foreground/50 hover:text-yellow-400 hover:bg-transparent transition-colors", data.is_favorite && "text-yellow-400 fill-yellow-400")}
                                        onClick={toggleFavorite}
                                    >
                                        <Star className={cn("h-4 w-4", data.is_favorite && "fill-yellow-400")} />
                                    </Button>
                                </div>
                                <span className="text-xs text-muted-foreground font-medium capitalize">{data.category || 'Login'}</span>
                            </div>
                        </div>
                    )}

                    {isEditing && (
                        <div className="flex gap-2 ml-2">
                            <Input
                                value={editForm.title}
                                onChange={e => setEditForm({ ...editForm, title: e.target.value })}
                                className="text-lg font-bold h-10 bg-secondary/50 border-transparent focus:bg-background focus:border-primary/30 px-3 w-64 transition-all rounded-lg shadow-sm"
                                placeholder="Title"
                                autoFocus
                            />
                        </div>
                    )}
                </div>

                <div className="flex items-center gap-2">
                    {isEditing ? (
                        <>
                            <Button size="sm" onClick={handleSave} disabled={saving} className="rounded-lg shadow-sm">
                                {saving ? <Loader2 className="h-4 w-4 animate-spin mr-2" /> : <Save className="h-4 w-4 mr-2" />}
                                {t.create.button_save}
                            </Button>
                            <Button variant="ghost" size="sm" onClick={() => setIsEditing(false)} className="rounded-lg hover:bg-secondary/80">
                                <X className="h-4 w-4 mr-2" />
                                {t.detail.button_cancel}
                            </Button>
                        </>
                    ) : (
                        <>
                            {!deleteConfirm ? (
                                <div className="flex items-center bg-secondary/30 rounded-lg p-1 border border-border/50">
                                    {isTrash ? (
                                        <Button variant="ghost" size="sm" onClick={handleRestore} className="text-primary hover:text-primary hover:bg-primary/10 h-8 gap-2 rounded-md">
                                            <RotateCcw className="h-3.5 w-3.5" />
                                            {t.detail.button_restore}
                                        </Button>
                                    ) : (
                                        <Button variant="ghost" size="icon" onClick={() => setIsEditing(true)} className="h-8 w-8 text-muted-foreground hover:text-primary hover:bg-primary/10 rounded-md transition-colors" title="Edit">
                                            <Edit3 className="h-4 w-4" />
                                        </Button>
                                    )}
                                    <div className="w-[1px] h-4 bg-border/50 mx-1" />
                                    <Button variant="ghost" size="icon" onClick={() => setDeleteConfirm(true)} className="h-8 w-8 text-muted-foreground hover:text-destructive hover:bg-destructive/10 rounded-md transition-colors" title="Delete">
                                        <Trash2 className="h-4 w-4" />
                                    </Button>
                                </div>
                            ) : (
                                <motion.div
                                    initial={{ opacity: 0, x: 10 }}
                                    animate={{ opacity: 1, x: 0 }}
                                    className="flex items-center space-x-2 bg-destructive/5 px-3 py-1.5 rounded-lg border border-destructive/20"
                                >
                                    <span className="text-xs text-destructive font-medium mr-1">{isTrash ? t.detail.confirm_permanent_delete : t.detail.confirm_delete}</span>
                                    <Button variant="destructive" size="sm" onClick={handleDelete} className="h-7 px-3 text-xs rounded-md shadow-sm">{isTrash ? t.detail.button_delete : t.detail.button_delete}</Button>
                                    <Button variant="ghost" size="sm" onClick={() => setDeleteConfirm(false)} className="h-7 px-2 text-xs hover:bg-destructive/10 text-destructive rounded-md">{t.detail.button_cancel}</Button>
                                </motion.div>
                            )}
                        </>
                    )}
                </div>
            </div>

            <div className="flex-1 overflow-auto p-1">
                <div className="grid grid-cols-12 gap-6 pb-8">
                    <div className="col-span-12 bg-card/50 backdrop-blur-sm rounded-xl border border-border/50 p-5 shadow-sm space-y-5">
                        <div className="grid grid-cols-12 gap-4">
                            <div className="col-span-12 md:col-span-6 space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.detail.label_username}</label>
                                {isEditing ? (
                                    <Input
                                        value={editForm.username}
                                        onChange={e => setEditForm({ ...editForm, username: e.target.value })}
                                        className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 h-10 text-sm transition-all rounded-lg"
                                        placeholder="Username"
                                    />
                                ) : (
                                    <div className="group relative">
                                        <div className="flex items-center px-4 py-2.5 bg-secondary/30 rounded-lg border border-transparent group-hover:border-border/60 transition-colors text-sm font-medium h-10 truncate select-all">
                                            {data.username || <span className="text-muted-foreground/40 italic">No username</span>}
                                        </div>
                                        {data.username && (
                                            <Button variant="ghost" size="icon" onClick={() => copyToClipboard(data.username!)} className="absolute right-1 top-1 h-8 w-8 opacity-0 group-hover:opacity-100 transition-opacity hover:bg-background/80 rounded-md">
                                                <Copy className="h-3.5 w-3.5" />
                                            </Button>
                                        )}
                                    </div>
                                )}
                            </div>

                            <div className="col-span-12 md:col-span-6 space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.detail.label_password}</label>
                                {isEditing ? (
                                    <div className="space-y-1">
                                        <div className="flex gap-2 relative">
                                            <Input
                                                type="text"
                                                value={editForm.password}
                                                onChange={e => setEditForm({ ...editForm, password: e.target.value })}
                                                className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 font-mono h-10 text-sm transition-all rounded-lg"
                                                placeholder="Password"
                                            />
                                            <Button
                                                ref={generatorBtnRef}
                                                variant="outline"
                                                size="icon"
                                                className={cn("shrink-0 h-10 w-10 rounded-lg border-border/50", showGenerator && "border-primary text-primary bg-primary/10")}
                                                onClick={toggleGenerator}
                                            >
                                                <Wand2 className="h-4 w-4" />
                                            </Button>
                                            {showGenerator && createPortal(
                                                <>
                                                    <div className="fixed inset-0 z-[9998]" onClick={() => setShowGenerator(false)} />
                                                    <div
                                                        className="fixed z-[9999] animate-slide-up"
                                                        style={{ top: generatorPos.top, right: generatorPos.right }}
                                                    >
                                                        <PasswordGenerator onSelect={(pwd) => {
                                                            setEditForm({ ...editForm, password: pwd });
                                                            setShowGenerator(false);
                                                        }} />
                                                    </div>
                                                </>,
                                                document.body
                                            )}
                                        </div>
                                        <div className="flex gap-1 h-1 mt-2 opacity-80 rounded-full overflow-hidden">
                                            {[0, 1, 2, 3].map((level) => {
                                                const strength = checkPasswordStrength(editForm.password);
                                                let color = "bg-secondary";
                                                if (editForm.password.length > 0) {
                                                    if (strength === 0) color = level === 0 ? "bg-red-500" : "bg-secondary";
                                                    if (strength === 1) color = level <= 1 ? "bg-yellow-500" : "bg-secondary";
                                                    if (strength === 2) color = level <= 2 ? "bg-blue-500" : "bg-secondary";
                                                    if (strength === 3) color = "bg-green-500";
                                                }
                                                return (
                                                    <div key={level} className={cn("flex-1 transition-colors duration-300", color)} />
                                                );
                                            })}
                                        </div>
                                    </div>
                                ) : (
                                    <div className="group relative">
                                        <div className="flex items-center justify-between px-4 py-2.5 bg-secondary/30 rounded-lg border border-transparent group-hover:border-border/60 transition-colors text-sm font-mono h-10">
                                            <span className="tracking-wider">{showPassword ? data.password_decrypted : "••••••••••••••••"}</span>
                                            <Button variant="ghost" size="sm" className="h-6 w-6 p-0 hover:bg-transparent text-muted-foreground hover:text-foreground transition-colors" onClick={() => setShowPassword(!showPassword)}>
                                                {showPassword ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                                            </Button>
                                        </div>
                                        <Button variant="ghost" size="icon" onClick={() => copyToClipboard(data.password_decrypted)} className="absolute right-9 top-1 h-8 w-8 opacity-0 group-hover:opacity-100 transition-opacity hover:bg-background/80 rounded-md">
                                            <Copy className="h-3.5 w-3.5" />
                                        </Button>
                                    </div>
                                )}
                            </div>
                        </div>
                    </div>

                    <div className="col-span-12 bg-card/50 backdrop-blur-sm rounded-xl border border-border/50 p-5 shadow-sm space-y-5">
                        <div className="grid grid-cols-12 gap-4">
                             <div className="col-span-12 space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.detail.label_website}</label>
                                {isEditing ? (
                                    <Input
                                        value={editForm.url}
                                        onChange={e => setEditForm({ ...editForm, url: e.target.value })}
                                        className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 h-10 text-sm transition-all rounded-lg"
                                        placeholder="https://example.com"
                                    />
                                ) : (
                                    <div className="group relative">
                                        <div
                                            className={cn(
                                                "flex items-center px-4 py-2.5 bg-secondary/30 rounded-lg border border-transparent group-hover:border-border/60 transition-colors text-sm h-10 truncate",
                                                data.url ? "text-primary hover:underline cursor-pointer" : "text-muted-foreground/40 italic"
                                            )}
                                            onClick={() => data.url && window.open(data.url, '_blank')}
                                        >
                                            {data.url && <ExternalLink className="h-3.5 w-3.5 mr-2 opacity-70" />}
                                            {data.url || "No website URL"}
                                        </div>
                                        {data.url && (
                                            <Button variant="ghost" size="icon" onClick={() => copyToClipboard(data.url!)} className="absolute right-1 top-1 h-8 w-8 opacity-0 group-hover:opacity-100 transition-opacity hover:bg-background/80 rounded-md">
                                                <Copy className="h-3.5 w-3.5" />
                                            </Button>
                                        )}
                                    </div>
                                )}
                            </div>

                            <div className="col-span-12 md:col-span-6 space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.detail.label_category}</label>
                                {isEditing ? (
                                    <CategorySelector
                                        value={editForm.category || 'login'}
                                        onChange={(val) => setEditForm({ ...editForm, category: val })}
                                    />
                                ) : (
                                    <div className="flex items-center px-4 py-2.5 bg-secondary/30 rounded-lg border border-transparent text-sm h-10 font-medium">
                                        <span className="capitalize">{data.category || 'Login'}</span>
                                    </div>
                                )}
                            </div>

                            {isEditing ? (
                                <div className="col-span-12 md:col-span-6 space-y-2">
                                    <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_totp}</label>
                                    <Input
                                        value={editForm.totpSecret}
                                        onChange={e => setEditForm({ ...editForm, totpSecret: e.target.value.replace(/\s/g, '').toUpperCase() })}
                                        placeholder={t.create.placeholder_totp}
                                        className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 font-mono tracking-widest placeholder:tracking-normal placeholder:font-sans h-10 text-sm transition-all rounded-lg"
                                    />
                                </div>
                            ) : (
                                (data.totp_secret_decrypted) && (
                                    <div className="col-span-12 space-y-2">
                                        <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.detail.label_totp}</label>
                                        <div
                                            className="group bg-blue-500/5 hover:bg-blue-500/10 border border-blue-500/10 hover:border-blue-500/20 rounded-xl h-20 flex flex-col items-center justify-center relative overflow-hidden cursor-pointer transition-all active:scale-[0.99] shadow-sm"
                                            onClick={() => copyToClipboard(totpCode)}
                                        >
                                            <div className="absolute top-0 left-0 h-0.5 bg-primary transition-all duration-1000 ease-linear shadow-[0_0_10px_rgba(59,130,246,0.5)]" style={{ width: `${totpProgress * 100}%` }} />
                                            <div className="flex items-center gap-4 z-10">
                                                <div className="font-mono text-3xl font-bold tracking-[0.3em] text-foreground flex items-center space-x-4">
                                                    <span>{totpCode.slice(0, 3)}</span>
                                                    <span>{totpCode.slice(3)}</span>
                                                </div>
                                            </div>
                                            <div className="absolute right-4 top-1/2 -translate-y-1/2 opacity-0 group-hover:opacity-100 transition-opacity p-2 bg-background/50 rounded-lg backdrop-blur-sm">
                                                <Copy className="h-4 w-4 text-primary" />
                                            </div>
                                        </div>
                                    </div>
                                )
                            )}
                        </div>
                    </div>

                    <div className="col-span-12 bg-card/50 backdrop-blur-sm rounded-xl border border-border/50 p-5 shadow-sm space-y-2 flex flex-col h-full">
                        <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.detail.label_notes}</label>
                        {isEditing ? (
                            <textarea
                                className="w-full rounded-lg border border-transparent bg-secondary/30 px-4 py-3 text-sm shadow-inner placeholder:text-muted-foreground/50 focus-visible:outline-none focus-visible:bg-background focus-visible:ring-2 focus-visible:ring-primary/20 resize-y min-h-[150px] transition-all"
                                value={editForm.notes}
                                onChange={e => setEditForm({ ...editForm, notes: e.target.value })}
                            />
                        ) : (
                            <div className="p-4 bg-secondary/30 rounded-lg border border-transparent text-sm whitespace-pre-wrap leading-relaxed min-h-[100px] text-foreground/80">
                                {data.notes_decrypted || <span className="text-muted-foreground/40 italic">{t.detail.no_notes}</span>}
                            </div>
                        )}
                    </div>
                </div>
            </div>
        </motion.div>
    );
}