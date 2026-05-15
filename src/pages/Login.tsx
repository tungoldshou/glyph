import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ArrowRight } from "lucide-react";
import { translations } from "@/lib/i18n";
import { toast } from "sonner";

interface LoginProps {
    isSetup: boolean;
    onSuccess: () => void;
}

export default function Login({ isSetup, onSuccess }: LoginProps) {
    const [password, setPassword] = useState("");
    const [error, setError] = useState("");
    const [loading, setLoading] = useState(false);
    const [statusMsg, setStatusMsg] = useState("");
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const language = useAppStore((state) => state.language);
    const t = translations[language];

    const handleSubmit = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!password) return;

        setLoading(true);
        setError("");
        setStatusMsg("");

        try {
            if (isSetup) {
                await invoke("register_user", { password });
                onSuccess();
                return;
            }

            const success = await invoke("login", { password });
            if (!success) {
                setError(t.login.error_password);
                return;
            }

            // One-time KDF upgrade for legacy vaults (UUID salt → v2 salt + strong Argon2).
            try {
                const needs = await invoke<boolean>("needs_rekey_migration");
                if (needs) {
                    setStatusMsg(t.login.upgrading_vault);
                    const backupPath = await invoke<string>("migrate_to_v2_keys", { password });
                    toast.success(t.login.upgraded_vault.replace("{path}", backupPath), { duration: 7000 });
                }
            } catch (mErr) {
                console.error("Rekey migration failed", mErr);
                toast.error(t.login.upgrade_failed + " (" + String(mErr) + ")", { duration: 6000 });
                // Continue — the original vault is untouched and login already succeeded.
            }

            setAuthenticated(true);
            onSuccess();
        } catch (err) {
            setError(String(err));
        } finally {
            setLoading(false);
            setStatusMsg("");
        }
    };

    return (
        <div data-tauri-drag-region className="relative flex min-h-screen w-full flex-col items-center justify-center bg-background">
            <div data-tauri-drag-region className="absolute inset-0 z-0" />

            <main className="relative z-10 w-full max-w-[320px] flex flex-col items-center">
                <div className="mb-12 flex flex-col items-center">
                    <div className="h-14 w-14 rounded-xl bg-foreground flex items-center justify-center mb-6 relative">
                        <div className="absolute h-2 w-2 rounded-full bg-background top-3.5 left-3.5" />
                        <div className="absolute h-2 w-2 rounded-full bg-background top-3.5 right-3.5 opacity-70" />
                        <div className="absolute h-6 w-2 rounded-full bg-background bottom-3" />
                    </div>
                    <h1 className="text-[19px] font-semibold tracking-tight text-foreground">
                        {isSetup ? t.login.title_setup : t.login.title_login}
                    </h1>
                    <p className="text-[13px] text-muted-foreground mt-1.5">
                        {isSetup ? t.login.subtitle_setup : t.login.subtitle_login}
                    </p>
                </div>

                <form onSubmit={handleSubmit} className="w-full">
                    <div className="relative">
                        <Input
                            type="password"
                            placeholder={isSetup ? t.login.placeholder_setup : t.login.placeholder_login}
                            value={password}
                            onChange={(e) => setPassword(e.target.value)}
                            disabled={loading}
                            className="h-10 pr-10"
                            autoFocus
                        />
                        <Button
                            size="icon"
                            type="submit"
                            variant="ghost"
                            className="absolute right-0.5 top-0.5 h-9 w-9 rounded-md text-muted-foreground hover:text-foreground"
                            disabled={!password || loading}
                        >
                            {loading ? (
                                <div className="h-3.5 w-3.5 animate-spin rounded-full border-[1.5px] border-foreground border-t-transparent" />
                            ) : (
                                <ArrowRight className="h-3.5 w-3.5" />
                            )}
                        </Button>
                    </div>

                    {statusMsg && (
                        <div className="mt-3 text-[12px] text-muted-foreground text-center">
                            {statusMsg}
                        </div>
                    )}

                    {error && (
                        <div className="mt-3 text-[13px] text-destructive text-center">
                            {error}
                        </div>
                    )}
                </form>
            </main>

            <footer className="absolute bottom-6 w-full text-center z-10">
                <p className="text-[11px] text-muted-foreground/60 tracking-wide">
                    {t.login.footer}
                </p>
            </footer>
        </div>
    );
}
