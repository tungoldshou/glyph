import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Lock, ArrowRight, ShieldCheck } from "lucide-react";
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
            await new Promise(r => setTimeout(r, 400));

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
        <div data-tauri-drag-region className="relative flex min-h-screen w-full flex-col items-center overflow-auto bg-background selection:bg-primary/20">
            {/* Background Ambient Glow */}
            <div className="fixed inset-0 bg-gradient-to-tr from-blue-500/10 via-transparent to-purple-500/10 pointer-events-none" />

            {/* Drag Region Layer */}
            <div data-tauri-drag-region className="fixed inset-0 z-0" />

            {/* Main Content Area */}
            <main className="flex-1 flex flex-col items-center justify-center w-full p-4 z-10 pointer-events-none">
                <div className="pointer-events-auto w-full max-w-sm flex flex-col items-center">
                    <AnimatePresence mode="wait">
                        <motion.div
                            key={isSetup ? "setup" : "login"}
                            initial={{ opacity: 0, scale: 0.95, y: 10 }}
                            animate={{ opacity: 1, scale: 1, y: 0 }}
                            exit={{ opacity: 0, scale: 1.05 }}
                            transition={{ duration: 0.4, type: "spring", stiffness: 100, damping: 20 }}
                            className="flex flex-col items-center space-y-8 max-w-sm w-full"
                        >
                            {/* Avatar / Icon */}
                            <div className="relative flex h-24 w-24 items-center justify-center rounded-full bg-secondary/50 backdrop-blur-sm shadow-xl ring-1 ring-border/50">
                                {isSetup ? (
                                    <ShieldCheck className="h-10 w-10 text-primary" />
                                ) : (
                                    <Lock className="h-10 w-10 text-primary" />
                                )}
                            </div>

                            {/* Text Info */}
                            <div className="text-center space-y-2">
                                <h1 className="text-3xl font-semibold tracking-tight text-foreground">
                                    {isSetup ? t.login.title_setup : t.login.title_login}
                                </h1>
                                <p className="text-sm text-muted-foreground/80 px-4">
                                    {isSetup ? t.login.subtitle_setup : t.login.subtitle_login}
                                </p>
                            </div>

                            {/* Input Field */}
                            <form onSubmit={handleSubmit} className="relative w-full max-w-[280px] group">
                                <div className="relative flex items-center">
                                    <Input
                                        type="password"
                                        placeholder={isSetup ? t.login.placeholder_setup : t.login.placeholder_login}
                                        value={password}
                                        onChange={(e) => setPassword(e.target.value)}
                                        disabled={loading}
                                        className="px-12 h-11 rounded-full border-2 border-transparent bg-secondary/60 hover:bg-secondary/80 focus:bg-background shadow-sm ring-1 ring-border/20 transition-all focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary focus-visible:border-transparent text-center placeholder:text-muted-foreground/50"
                                        autoFocus
                                    />
                                    <div className="absolute right-1.5 top-1.5 bottom-1.5 flex items-center">
                                        {loading ? (
                                            <div className="h-8 w-8 flex items-center justify-center bg-background/50 rounded-full">
                                                <div className="h-4 w-4 animate-spin rounded-full border-2 border-primary border-t-transparent" />
                                            </div>
                                        ) : (
                                            <Button
                                                size="icon"
                                                type="submit"
                                                variant="ghost"
                                                className="h-8 w-8 rounded-full hover:bg-primary hover:text-primary-foreground transition-colors disabled:opacity-0"
                                                disabled={!password}
                                            >
                                                <ArrowRight className="h-4 w-4" />
                                            </Button>
                                        )}
                                    </div>
                                </div>

                                {error && (
                                    <motion.p
                                        initial={{ opacity: 0, height: 0 }}
                                        animate={{ opacity: 1, height: "auto" }}
                                        className="mt-3 text-center text-sm text-destructive font-medium bg-destructive/10 py-1 px-3 rounded-full"
                                    >
                                        {error}
                                    </motion.p>
                                )}
                            </form>
                        </motion.div>
                    </AnimatePresence>
                </div>
            </main>

            {/* Footer */}
            <footer className="py-6 text-center z-10">
                <p className="text-xs text-muted-foreground/40 font-medium">
                    {t.login.footer}
                </p>
            </footer>
        </div>
    );
}

