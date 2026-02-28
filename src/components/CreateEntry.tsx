import { useState, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ArrowLeft, Wand2, Save, Loader2 } from "lucide-react";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import PasswordGenerator from "./PasswordGenerator";
import { checkPasswordStrength } from "@/lib/password";
import CategorySelector from "./CategorySelector";
import { cn } from "@/lib/utils";
import { motion } from "framer-motion";
import { createPortal } from "react-dom";

interface CreateEntryProps {
    onBack: () => void;
    onSuccess: () => void;
}

export default function CreateEntry({ onBack, onSuccess }: CreateEntryProps) {
    const [title, setTitle] = useState("");
    const [username, setUsername] = useState("");
    const [password, setPassword] = useState("");
    const [url, setUrl] = useState("");
    const [notes, setNotes] = useState("");
    const [category, setCategory] = useState("login");
    const [totpSecret, setTotpSecret] = useState("");
    const [loading, setLoading] = useState(false);
    const [error, setError] = useState("");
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

    const language = useAppStore((state) => state.language);
    const t = translations[language];

    const handleSubmit = async (e: React.FormEvent) => {
        e.preventDefault();
        setLoading(true);
        setError("");

        try {
            await invoke("create_entry", {
                title,
                username: username || null,
                passwordClear: password,
                notesClear: notes || null,
                totpSecretClear: totpSecret || null,
                url: url || null,
                category,
                isFavorite: false
            });
            onSuccess();
        } catch (err) {
            setError(String(err));
        } finally {
            setLoading(false);
        }
    };

    return (
        <motion.div 
            initial={{ opacity: 0, scale: 0.95 }}
            animate={{ opacity: 1, scale: 1 }}
            className="h-full flex flex-col relative"
        >
            <div className="flex items-center justify-between mb-6 pt-2 px-2">
                <Button variant="ghost" size="sm" onClick={onBack} className="gap-1.5 text-muted-foreground hover:text-foreground pl-1 pr-3 rounded-full hover:bg-secondary/80">
                    <ArrowLeft className="h-4 w-4" />
                    <span className="font-medium">{t.common?.back || "Back"}</span>
                </Button>
                <div className="flex items-center gap-2">
                    <Button onClick={handleSubmit} disabled={loading || !title} className="rounded-lg shadow-sm">
                        {loading ? <Loader2 className="h-4 w-4 animate-spin mr-2" /> : <Save className="h-4 w-4 mr-2" />}
                        {loading ? t.create.button_saving : t.create.button_save}
                    </Button>
                </div>
            </div>

            <div className="flex-1 overflow-auto p-1 pb-8">
                <div className="grid grid-cols-12 gap-6">
                    <div className="col-span-12 bg-card/50 backdrop-blur-sm rounded-xl border border-border/50 p-5 shadow-sm space-y-5">
                        <div className="space-y-4">
                            <div className="space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_title} <span className="text-destructive">*</span></label>
                                <Input
                                    value={title}
                                    onChange={e => setTitle(e.target.value)}
                                    placeholder={t.create.placeholder_title}
                                    required
                                    className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 h-10 text-base font-semibold transition-all rounded-lg"
                                    autoFocus
                                />
                            </div>

                            <div className="grid grid-cols-12 gap-4">
                                <div className="col-span-12 md:col-span-6 space-y-2">
                                    <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_username}</label>
                                    <Input
                                        value={username}
                                        onChange={e => setUsername(e.target.value)}
                                        placeholder={t.create.placeholder_username}
                                        className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 h-10 text-sm transition-all rounded-lg"
                                    />
                                </div>

                                <div className="col-span-12 md:col-span-6 space-y-2 relative z-20">
                                    <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_password}</label>
                                    <div className="flex gap-2 relative">
                                        <Input
                                            type="text"
                                            value={password}
                                            onChange={e => setPassword(e.target.value)}
                                            placeholder="••••••••"
                                            className="bg-secondary/50 border-transparent focus-visible:bg-background focus-visible:border-primary/30 font-mono h-10 text-sm transition-all rounded-lg"
                                        />
                                        <Button
                                            ref={generatorBtnRef}
                                            type="button"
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
                                                        setPassword(pwd);
                                                        setShowGenerator(false);
                                                    }} />
                                                </div>
                                            </>,
                                            document.body
                                        )}
                                    </div>
                                    <div className="flex gap-1 h-1 mt-2 opacity-80 rounded-full overflow-hidden">
                                        {[0, 1, 2, 3].map((level) => {
                                            const strength = checkPasswordStrength(password);
                                            let color = "bg-secondary";
                                            if (password.length > 0) {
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
                            </div>
                        </div>
                    </div>

                    <div className="col-span-12 bg-card/50 backdrop-blur-sm rounded-xl border border-border/50 p-5 shadow-sm space-y-5">
                        <div className="grid grid-cols-12 gap-4">
                            <div className="col-span-12 space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_website}</label>
                                <Input
                                    value={url}
                                    onChange={e => setUrl(e.target.value)}
                                    placeholder={t.create.placeholder_website}
                                    className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 h-10 text-sm transition-all rounded-lg"
                                />
                            </div>

                            <div className="col-span-12 md:col-span-6 space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_category}</label>
                                <CategorySelector value={category} onChange={setCategory} />
                            </div>

                            <div className="col-span-12 md:col-span-6 space-y-2">
                                <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_totp}</label>
                                <Input
                                    value={totpSecret}
                                    onChange={e => setTotpSecret(e.target.value.replace(/\s/g, '').toUpperCase())}
                                    placeholder={t.create.placeholder_totp}
                                    className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/30 font-mono tracking-widest placeholder:tracking-normal placeholder:font-sans h-10 text-sm transition-all rounded-lg"
                                />
                            </div>
                        </div>
                    </div>

                    <div className="col-span-12 bg-card/50 backdrop-blur-sm rounded-xl border border-border/50 p-5 shadow-sm space-y-2">
                        <label className="text-[11px] font-bold text-muted-foreground/70 uppercase tracking-wider pl-1">{t.create.label_notes}</label>
                        <textarea
                            className="w-full rounded-lg border border-transparent bg-secondary/30 px-4 py-3 text-sm shadow-inner placeholder:text-muted-foreground/50 focus-visible:outline-none focus-visible:bg-background focus-visible:ring-2 focus-visible:ring-primary/20 resize-y min-h-[120px] transition-all"
                            value={notes}
                            onChange={e => setNotes(e.target.value)}
                            placeholder={t.create.placeholder_notes}
                        />
                    </div>
                </div>

                {error && (
                    <motion.div 
                        initial={{ opacity: 0, y: 10 }} 
                        animate={{ opacity: 1, y: 0 }}
                        className="mt-4 p-4 bg-destructive/10 text-destructive rounded-xl text-center text-sm font-medium border border-destructive/20"
                    >
                        {error}
                    </motion.div>
                )}
            </div>
        </motion.div>
    );
}
