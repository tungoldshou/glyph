import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ArrowLeft, Copy, Eye, EyeOff, Trash2, Loader2, Edit3, Save, X, Wand2, Star, RotateCcw } from "lucide-react";
import { motion } from "framer-motion";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import * as OTPAuth from "otpauth";
import { toast } from "sonner";
import PasswordGenerator from "./PasswordGenerator";
import { checkPasswordStrength } from "@/lib/password";
import CategorySelector, { CATEGORIES } from "./CategorySelector";
import { cn } from "@/lib/utils";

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

    // Edit Mode State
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

    // TOTP State
    const [totpCode, setTotpCode] = useState("");
    const [totpProgress, setTotpProgress] = useState(0);

    const language = useAppStore((state) => state.language);
    const t = translations[language];

    const fetchDetail = async () => {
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
                category: (res as any).category || "login",
                isFavorite: res.is_favorite
            });
        } catch (e) {
            setError(String(e));
        } finally {
            setLoading(false);
        }
    };

    useEffect(() => {
        fetchDetail();
    }, [id]);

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

    const copyToClipboard = (text: string) => {
        navigator.clipboard.writeText(text);
        toast.success(t.detail.toast_copied, {
            duration: 2000,
            icon: <Copy className="h-4 w-4" />,
        });

        // Auto-clear clipboard
        setTimeout(() => {
            navigator.clipboard.writeText("");
            toast.info(t.detail.toast_clipboard_cleared, {
                duration: 3000,
                icon: <Trash2 className="h-4 w-4" />,
            });
        }, 30000);
    };

    const handleDelete = async () => {
        try {
            if (data?.deleted_at) {
                // Determine if this is restore or permanent delete
                // But this function is usually for delete button.
                // If in trash, button should be "Permanent Delete".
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
            // Notify parent to refresh list? onDelete is kinda "close detail and refresh".
            // Since we restore, it moves from trash to active. If we are in trash view, it should disappear from list.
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
            fetchDetail(); // Refresh data
        } catch (e) {
            setError(String(e));
        } finally {
            setSaving(false);
        }
    };

    const toggleFavorite = async () => {
        if (!data) return;
        const newVal = !data.is_favorite;
        // Optimistic update
        setData({ ...data, is_favorite: newVal });
        setEditForm({ ...editForm, isFavorite: newVal });
        try {
            await invoke("toggle_favorite", { id, is_favorite: newVal });
        } catch (e) {
            console.error(e);
            // Revert
            setData({ ...data, is_favorite: !newVal });
        }
    }

    if (loading) return <div className="flex justify-center p-8"><Loader2 className="animate-spin" /></div>;
    if (error) return <div className="text-destructive p-4">Error: {error}</div>;
    if (!data) return null;

    const isTrash = !!data.deleted_at;

    return (
        <div className="h-full flex flex-col bg-background/50 relative">
            {isTrash && (
                <div className="bg-destructive/10 text-destructive text-xs py-1 text-center font-medium border-b border-destructive/20">
                    {t.detail.trash_warning}
                </div>
            )}
            {/* Header */}
            <div className="flex items-center justify-between mb-4 pt-2 px-2">
                <div className="flex items-center gap-3">
                    <Button variant="ghost" size="sm" onClick={onBack} className="gap-1 text-muted-foreground hover:text-foreground pl-0 pr-2">
                        <ArrowLeft className="h-4 w-4" />
                        <span>{t.common?.back || "Back"}</span>
                    </Button>

                    {!isEditing && (
                        <div className="flex items-center gap-2">
                            <div className="h-8 w-8 rounded-lg bg-primary/10 flex items-center justify-center text-primary">
                                {(() => {
                                    const cat = CATEGORIES.find(c => c.id === (data.category || 'login'));
                                    const Icon = cat ? cat.icon : CATEGORIES[0].icon;
                                    return <Icon className="h-4 w-4" />;
                                })()}
                            </div>
                            <div className="flex items-center gap-2">
                                <h2 className="text-lg font-bold tracking-tight">{data.title}</h2>
                                <Button
                                    variant="ghost"
                                    size="icon"
                                    className={cn("h-6 w-6 text-muted-foreground hover:text-yellow-400", data.is_favorite && "text-yellow-400 fill-yellow-400")}
                                    onClick={toggleFavorite}
                                >
                                    <Star className={cn("h-4 w-4", data.is_favorite && "fill-yellow-400")} />
                                </Button>
                            </div>
                        </div>
                    )}

                    {isEditing && (
                        <div className="flex gap-2">
                            <Input
                                value={editForm.title}
                                onChange={e => setEditForm({ ...editForm, title: e.target.value })}
                                className="text-lg font-bold h-9 bg-transparent border-transparent focus:bg-secondary/50 focus:border-input px-2 w-48 transition-all"
                                placeholder="Title"
                                autoFocus
                            />
                            <Button
                                variant="ghost"
                                size="icon"
                                className={cn("h-9 w-9 text-muted-foreground hover:text-yellow-400", editForm.isFavorite && "text-yellow-400 fill-yellow-400")}
                                onClick={() => setEditForm({ ...editForm, isFavorite: !editForm.isFavorite })}
                            >
                                <Star className={cn("h-4 w-4", editForm.isFavorite && "fill-yellow-400")} />
                            </Button>
                        </div>
                    )}
                </div>

                <div className="flex items-center space-x-1">
                    {isEditing ? (
                        <>
                            <Button size="sm" onClick={handleSave} disabled={saving}>
                                {saving ? <Loader2 className="h-4 w-4 animate-spin mr-2" /> : <Save className="h-4 w-4 mr-2" />}
                                {t.create.button_save}
                            </Button>
                            <Button variant="ghost" size="sm" onClick={() => setIsEditing(false)}>
                                <X className="h-4 w-4 mr-2" />
                                {t.detail.button_cancel}
                            </Button>
                        </>
                    ) : (
                        <>
                            {!deleteConfirm ? (
                                <>
                                    {isTrash ? (
                                        <Button variant="outline" size="sm" onClick={handleRestore} className="text-primary hover:text-primary mr-2 gap-2 h-8">
                                            <RotateCcw className="h-4 w-4" />
                                            {t.detail.button_restore}
                                        </Button>
                                    ) : (
                                        <Button variant="ghost" size="icon" onClick={() => setIsEditing(true)} className="text-muted-foreground hover:text-primary hover:bg-primary/10">
                                            <Edit3 className="h-5 w-5" />
                                        </Button>
                                    )}
                                    <Button variant="ghost" size="icon" onClick={() => setDeleteConfirm(true)} className="text-muted-foreground hover:text-destructive hover:bg-destructive/10">
                                        <Trash2 className="h-5 w-5" />
                                    </Button>
                                </>
                            ) : (
                                <motion.div
                                    initial={{ opacity: 0, x: 10 }}
                                    animate={{ opacity: 1, x: 0 }}
                                    className="flex items-center space-x-2 bg-destructive/10 px-3 py-1 rounded-full"
                                >
                                    <span className="text-xs text-destructive font-medium">{isTrash ? t.detail.confirm_permanent_delete : t.detail.confirm_delete}</span>
                                    <Button variant="destructive" size="sm" onClick={handleDelete} className="h-7 px-3 text-xs">{isTrash ? t.detail.button_delete : t.detail.button_delete}</Button>
                                    <Button variant="ghost" size="sm" onClick={() => setDeleteConfirm(false)} className="h-7 px-2 text-xs hover:bg-transparent">{t.detail.button_cancel}</Button>
                                </motion.div>
                            )}
                        </>
                    )}
                </div>
            </div>

            <div className="flex-1 overflow-auto p-2">
                <div className="grid grid-cols-12 gap-4">
                    {/* Username - Half Width */}
                    <div className="col-span-12 md:col-span-6 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.detail.label_username}</label>
                        {isEditing ? (
                            <Input
                                value={editForm.username}
                                onChange={e => setEditForm({ ...editForm, username: e.target.value })}
                                className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 h-9 text-sm"
                            />
                        ) : (
                            <div className="group relative">
                                <div className="flex items-center px-3 py-2 bg-secondary/30 rounded-md border border-transparent group-hover:border-border transition-colors text-sm font-medium h-9 truncate">
                                    {data.username || <span className="text-muted-foreground/40">—</span>}
                                </div>
                                {data.username && (
                                    <Button variant="ghost" size="icon" onClick={() => copyToClipboard(data.username!)} className="absolute right-0 top-0 h-9 w-9 opacity-0 group-hover:opacity-100 transition-opacity">
                                        <Copy className="h-3.5 w-3.5" />
                                    </Button>
                                )}
                            </div>
                        )}
                    </div>

                    {/* Password - Half Width */}
                    <div className="col-span-12 md:col-span-6 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.detail.label_password}</label>
                        {isEditing ? (
                            <div className="space-y-1">
                                <div className="flex gap-2 relative">
                                    <Input
                                        type="text"
                                        value={editForm.password}
                                        onChange={e => setEditForm({ ...editForm, password: e.target.value })}
                                        className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 font-mono h-9 text-sm"
                                    />
                                    <Button
                                        variant="outline"
                                        size="icon"
                                        className={cn("shrink-0 h-9 w-9", showGenerator && "border-primary text-primary bg-primary/10")}
                                        onClick={() => setShowGenerator(!showGenerator)}
                                    >
                                        <Wand2 className="h-3.5 w-3.5" />
                                    </Button>
                                    {showGenerator && (
                                        <div className="absolute right-0 top-10 z-50">
                                            <div className="fixed inset-0 z-40" onClick={() => setShowGenerator(false)} />
                                            <div className="relative z-50">
                                                <PasswordGenerator onSelect={(pwd) => {
                                                    setEditForm({ ...editForm, password: pwd });
                                                    setShowGenerator(false);
                                                }} />
                                            </div>
                                        </div>
                                    )}
                                </div>
                                <div className="flex gap-1 h-0.5 mt-1.5 opacity-80">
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
                                            <div key={level} className={cn("flex-1 rounded-full transition-colors duration-300", color)} />
                                        );
                                    })}
                                </div>
                            </div>
                        ) : (
                            <div className="group relative">
                                <div className="flex items-center justify-between px-3 py-2 bg-secondary/30 rounded-md border border-transparent group-hover:border-border transition-colors text-sm font-mono h-9">
                                    <span>{showPassword ? data.password_decrypted : "••••••••••••••••"}</span>
                                    <Button variant="ghost" size="sm" className="h-5 w-5 p-0 hover:bg-transparent" onClick={() => setShowPassword(!showPassword)}>
                                        {showPassword ? <EyeOff className="h-3.5 w-3.5 text-muted-foreground" /> : <Eye className="h-3.5 w-3.5 text-muted-foreground" />}
                                    </Button>
                                </div>
                                <Button variant="ghost" size="icon" onClick={() => copyToClipboard(data.password_decrypted)} className="absolute right-8 top-0 h-9 w-9 opacity-0 group-hover:opacity-100 transition-opacity">
                                    <Copy className="h-3.5 w-3.5" />
                                </Button>
                            </div>
                        )}
                    </div>

                    {/* Website - Full Width */}
                    <div className="col-span-12 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.detail.label_website}</label>
                        {isEditing ? (
                            <Input
                                value={editForm.url}
                                onChange={e => setEditForm({ ...editForm, url: e.target.value })}
                                className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 h-9 text-sm"
                            />
                        ) : (
                            <div className="group relative">
                                <div
                                    className={cn(
                                        "flex items-center px-3 py-2 bg-secondary/30 rounded-md border border-transparent group-hover:border-border transition-colors text-sm h-9 truncate",
                                        data.url && "text-blue-500 hover:text-blue-600 cursor-pointer"
                                    )}
                                    onClick={() => data.url && window.open(data.url, '_blank')}
                                >
                                    {data.url || <span className="text-muted-foreground/40">—</span>}
                                </div>
                                {data.url && (
                                    <Button variant="ghost" size="icon" onClick={() => copyToClipboard(data.url!)} className="absolute right-0 top-0 h-9 w-9 opacity-0 group-hover:opacity-100 transition-opacity">
                                        <Copy className="h-3.5 w-3.5" />
                                    </Button>
                                )}
                            </div>
                        )}
                    </div>

                    {/* Category - Half Width */}
                    <div className="col-span-12 md:col-span-6 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.detail.label_category}</label>
                        {isEditing ? (
                            <CategorySelector
                                value={editForm.category || 'login'}
                                onChange={(val) => setEditForm({ ...editForm, category: val })}
                            />
                        ) : (
                            <div className="flex items-center px-3 py-2 bg-secondary/30 rounded-md border border-transparent text-sm h-9">
                                <span className="capitalize">{data.category || 'Login'}</span>
                            </div>
                        )}
                    </div>

                    {/* TOTP 2FA Secret - Half Width (Edit) or Full Width (View) */}
                    {isEditing ? (
                        <div className="col-span-12 md:col-span-6 space-y-1.5">
                            <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_totp}</label>
                            <Input
                                value={editForm.totpSecret}
                                onChange={e => setEditForm({ ...editForm, totpSecret: e.target.value.replace(/\s/g, '').toUpperCase() })}
                                placeholder={t.create.placeholder_totp}
                                className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 font-mono tracking-widest placeholder:tracking-normal placeholder:font-sans h-9 text-sm"
                            />
                        </div>
                    ) : (
                        (data.totp_secret_decrypted) && (
                            <div className="col-span-12 space-y-1.5">
                                <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.detail.label_totp}</label>
                                <div
                                    className="group bg-blue-500/10 border border-blue-500/20 rounded-lg h-16 flex flex-col items-center justify-center relative overflow-hidden cursor-pointer hover:bg-blue-500/20 transition-all active:scale-[0.99]"
                                    onClick={() => copyToClipboard(totpCode)}
                                >
                                    <div className="absolute top-0 left-0 h-0.5 bg-blue-500 transition-all duration-1000 ease-linear" style={{ width: `${totpProgress * 100}%` }} />
                                    <div className="flex items-center gap-4 z-10">
                                        <div className="font-mono text-2xl font-bold tracking-[0.2em] text-foreground flex items-center space-x-3">
                                            <span>{totpCode.slice(0, 3)}</span>
                                            <span>{totpCode.slice(3)}</span>
                                        </div>
                                    </div>
                                    <div className="absolute right-4 top-1/2 -translate-y-1/2 opacity-0 group-hover:opacity-100 transition-opacity">
                                        <Copy className="h-4 w-4 text-blue-500" />
                                    </div>
                                </div>
                            </div>
                        )
                    )}

                    {/* Notes - Full Width, taller */}
                    <div className="col-span-12 space-y-1.5 flex flex-col h-full">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.detail.label_notes}</label>
                        {isEditing ? (
                            <textarea
                                className="w-full rounded-md border border-transparent bg-secondary/30 px-3 py-2 text-sm shadow-sm placeholder:text-muted-foreground/50 focus-visible:outline-none focus-visible:bg-background focus-visible:ring-2 focus-visible:ring-primary/50 resize-y min-h-[120px]"
                                value={editForm.notes}
                                onChange={e => setEditForm({ ...editForm, notes: e.target.value })}
                            />
                        ) : (
                            <div className="p-3 bg-secondary/30 rounded-md border border-transparent group-hover:border-border transition-colors text-sm whitespace-pre-wrap leading-relaxed min-h-[120px]">
                                {data.notes_decrypted || <span className="text-muted-foreground/40 italic">{t.detail.no_notes}</span>}
                            </div>
                        )}
                    </div>
                </div>
            </div>
        </div>
    );
}
