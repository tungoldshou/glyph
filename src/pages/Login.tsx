import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Lock, ArrowRight, ShieldCheck, Sparkles } from "lucide-react";
import { motion, AnimatePresence } from "framer-motion";
import { translations } from "@/lib/i18n";

interface LoginProps {
    isSetup: boolean;
    onSuccess: () => void;
}

export default function Login({ isSetup, onSuccess }: LoginProps) {
    const [password, setPassword] = useState("");
    const [error, setError] = useState("");
    const [loading, setLoading] = useState(false);
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const language = useAppStore((state) => state.language);
    const t = translations[language];

    const handleSubmit = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!password) return;

        setLoading(true);
        setError("");

        try {
            await new Promise(r => setTimeout(r, 600));

            if (isSetup) {
                await invoke("register_user", { password });
                onSuccess();
            } else {
                const success = await invoke("login", { password });
                if (success) {
                    setAuthenticated(true);
                    onSuccess();
                } else {
                    setError(t.login.error_password);
                }
            }
        } catch (err) {
            setError(String(err));
        } finally {
            setLoading(false);
        }
    };

    return (
        <div data-tauri-drag-region className="relative flex min-h-screen w-full flex-col items-center justify-center overflow-hidden bg-background">
            <div className="fixed inset-0 pointer-events-none">
                <div className="absolute top-[-20%] left-[-10%] w-[70%] h-[70%] bg-primary/10 rounded-full blur-[120px] animate-pulse duration-[8000ms]" />
                <div className="absolute bottom-[-20%] right-[-10%] w-[60%] h-[60%] bg-primary/5 rounded-full blur-[100px] animate-pulse duration-[10000ms]" />
            </div>

            <div data-tauri-drag-region className="fixed inset-0 z-0" />


            <main className="relative z-10 w-full flex flex-col items-center">
                <AnimatePresence mode="wait">
                    <motion.div
                        key={isSetup ? "setup" : "login"}
                        initial={{ opacity: 0, scale: 0.9, y: 20 }}
                        animate={{ opacity: 1, scale: 1, y: 0 }}
                        exit={{ opacity: 0, scale: 1.05 }}
                        transition={{ duration: 0.5, type: "spring", stiffness: 100, damping: 15 }}
                        className="flex flex-col items-center space-y-8 w-full max-w-sm"
                    >
                        <div className="glass-card w-full rounded-2xl p-8 flex flex-col items-center space-y-8 shadow-2xl ring-1 ring-white/20 dark:ring-white/5 relative overflow-hidden">
                            <div className="absolute inset-0 bg-gradient-to-b from-white/10 to-transparent pointer-events-none" />

                            <motion.div
                                initial={{ y: -20, opacity: 0 }}
                                animate={{ y: 0, opacity: 1 }}
                                transition={{ delay: 0.2 }}
                                className="relative flex h-20 w-20 items-center justify-center rounded-2xl bg-gradient-to-br from-primary/10 to-primary/5 shadow-lg ring-1 ring-black/5 dark:ring-white/10"
                            >
                                {isSetup ? (
                                    <ShieldCheck className="h-9 w-9 text-primary" />
                                ) : (
                                    <Lock className="h-9 w-9 text-primary" />
                                )}
                                <div className="absolute inset-0 rounded-2xl ring-1 ring-inset ring-primary/20" />
                            </motion.div>

                            <div className="text-center space-y-2 z-10">
                                <h1 className="text-2xl font-bold tracking-tight text-foreground/90">
                                    {isSetup ? t.login.title_setup : t.login.title_login}
                                </h1>
                                <p className="text-sm text-muted-foreground">
                                    {isSetup ? t.login.subtitle_setup : t.login.subtitle_login}
                                </p>
                            </div>

                            <form onSubmit={handleSubmit} className="w-full relative group z-10">
                                <div className="relative flex items-center">
                                    <Input
                                        type="password"
                                        placeholder={isSetup ? t.login.placeholder_setup : t.login.placeholder_login}
                                        value={password}
                                        onChange={(e) => setPassword(e.target.value)}
                                        disabled={loading}
                                        className="pl-4 pr-12 h-12 rounded-xl border-border bg-background hover:bg-secondary/50 focus:bg-background shadow-sm text-center placeholder:text-muted-foreground/40 text-lg tracking-widest transition-colors-smooth"
                                        autoFocus
                                    />
                                    <div className="absolute right-1.5 top-1.5 bottom-1.5 flex items-center">
                                        {loading ? (
                                            <div className="h-9 w-9 flex items-center justify-center bg-background/50 rounded-lg">
                                                <div className="h-4 w-4 animate-spin rounded-full border-2 border-primary border-t-transparent" />
                                            </div>
                                        ) : (
                                            <Button
                                                size="icon"
                                                type="submit"
                                                variant="ghost"
                                                className="h-9 w-9 rounded-lg hover:bg-primary hover:text-primary-foreground transition-colors-smooth disabled:opacity-0 disabled:pointer-events-none"
                                                disabled={!password}
                                            >
                                                <ArrowRight className="h-4 w-4" />
                                            </Button>
                                        )}
                                    </div>
                                </div>

                                {error && (
                                    <motion.div
                                        initial={{ opacity: 0, height: 0, marginTop: 0 }}
                                        animate={{ opacity: 1, height: "auto", marginTop: 12 }}
                                        className="overflow-hidden"
                                    >
                                        <div className="bg-destructive/10 text-destructive text-sm px-4 py-2.5 rounded-lg text-center font-medium border border-destructive/20 shadow-sm">
                                            {error}
                                        </div>
                                    </motion.div>
                                )}
                            </form>
                        </div>
                        
                        {isSetup && (
                            <motion.div
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                transition={{ delay: 0.5 }}
                                className="flex items-center gap-2 text-xs text-muted-foreground/60 bg-primary/10 px-3 py-1.5 rounded-full border border-primary/20"
                            >
                                <Sparkles className="h-3 w-3 text-primary" />
                                <span>Offline & Secure Vault</span>
                            </motion.div>
                        )}
                    </motion.div>
                </AnimatePresence>
            </main>

            <footer className="absolute bottom-6 w-full text-center z-10">
                <p className="text-[10px] text-muted-foreground/30 font-medium tracking-widest uppercase">
                    {t.login.footer}
                </p>
            </footer>
        </div>
    );
}