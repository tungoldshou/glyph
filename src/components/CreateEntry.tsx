import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ArrowLeft, Wand2 } from "lucide-react";
import { useAppStore } from "../store";
import { translations } from "@/lib/i18n";
import PasswordGenerator from "./PasswordGenerator";
import { checkPasswordStrength } from "@/lib/password";
import CategorySelector from "./CategorySelector";
import { cn } from "@/lib/utils";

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
        <div className="h-full flex flex-col bg-background/50">
            <div className="flex items-center px-1 pb-4 pt-1">
                <Button variant="ghost" size="sm" onClick={onBack} className="gap-1 text-muted-foreground hover:text-foreground pl-0 pr-2">
                    <ArrowLeft className="h-4 w-4" />
                    <span>{t.common?.back || "Back"}</span>
                </Button>
            </div>

            <form onSubmit={handleSubmit} className="flex-1 overflow-auto px-1">
                <div className="grid grid-cols-12 gap-4">
                    <div className="col-span-12 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_title} <span className="text-destructive">*</span></label>
                        <Input
                            value={title}
                            onChange={e => setTitle(e.target.value)}
                            placeholder={t.create.placeholder_title}
                            required
                            className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 h-9 text-sm"
                            autoFocus
                        />
                    </div>

                    <div className="col-span-12 md:col-span-6 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_username}</label>
                        <Input
                            value={username}
                            onChange={e => setUsername(e.target.value)}
                            placeholder={t.create.placeholder_username}
                            className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 h-9 text-sm"
                        />
                    </div>

                    <div className="col-span-12 md:col-span-6 space-y-1.5 relative z-20">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_password}</label>
                        <div className="flex gap-2 relative">
                            <Input
                                type="text"
                                value={password}
                                onChange={e => setPassword(e.target.value)}
                                placeholder="••••••••"
                                className="bg-secondary/50 border-transparent focus-visible:bg-background focus-visible:border-primary/50 font-mono h-9 text-sm"
                            />
                            <Button
                                type="button"
                                variant="outline"
                                size="icon"
                                className={cn("shrink-0 h-9 w-9 transition-colors", showGenerator && "border-primary text-primary bg-primary/10")}
                                onClick={() => setShowGenerator(!showGenerator)}
                            >
                                <Wand2 className="h-3.5 w-3.5" />
                            </Button>

                            {showGenerator && (
                                <div className="absolute right-0 top-11 z-50">
                                    <div className="fixed inset-0 z-40" onClick={() => setShowGenerator(false)} />
                                    <div className="relative z-50">
                                        <PasswordGenerator onSelect={(pwd) => {
                                            setPassword(pwd);
                                            setShowGenerator(false);
                                        }} />
                                    </div>
                                </div>
                            )}
                        </div>
                        <div className="flex gap-1 h-0.5 mt-1.5 opacity-80">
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
                                    <div key={level} className={cn("flex-1 rounded-full transition-colors duration-300", color)} />
                                );
                            })}
                        </div>
                    </div>

                    <div className="col-span-12 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_website}</label>
                        <Input
                            value={url}
                            onChange={e => setUrl(e.target.value)}
                            placeholder={t.create.placeholder_website}
                            className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 h-9 text-sm"
                        />
                    </div>

                    <div className="col-span-12 md:col-span-6 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_category}</label>
                        <CategorySelector value={category} onChange={setCategory} />
                    </div>

                    <div className="col-span-12 md:col-span-6 space-y-1.5">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_totp}</label>
                        <Input
                            value={totpSecret}
                            onChange={e => setTotpSecret(e.target.value.replace(/\s/g, '').toUpperCase())}
                            placeholder={t.create.placeholder_totp}
                            className="bg-secondary/30 border-transparent focus-visible:bg-background focus-visible:border-primary/50 font-mono tracking-widest placeholder:tracking-normal placeholder:font-sans h-9 text-sm"
                        />
                    </div>

                    <div className="col-span-12 space-y-1.5 flex flex-col">
                        <label className="text-[10px] font-bold text-muted-foreground uppercase tracking-wider pl-1">{t.create.label_notes}</label>
                        <textarea
                            className="w-full rounded-md border border-transparent bg-secondary/30 px-3 py-2 text-sm shadow-sm placeholder:text-muted-foreground/50 focus-visible:outline-none focus-visible:bg-background focus-visible:ring-2 focus-visible:ring-primary/50 resize-y min-h-[100px]"
                            value={notes}
                            onChange={e => setNotes(e.target.value)}
                            placeholder={t.create.placeholder_notes}
                        />
                    </div>
                </div>

                {error && <p className="text-sm text-destructive text-center py-2">{error}</p>}

                <div className="flex justify-end pt-4">
                    <Button type="submit" disabled={loading} className="w-full sm:w-auto min-w-[100px]">
                        {loading ? t.create.button_saving : t.create.button_save}
                    </Button>
                </div>
            </form>
        </div>
    );
}
