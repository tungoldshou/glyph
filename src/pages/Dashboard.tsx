import { useEffect, useState, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useAppStore, VaultEntry } from "../store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Plus, Search, Lock, Settings as SettingsIcon, LogOut, List as ListIcon, User, Key, Copy, Smartphone, Star, Trash2 } from "lucide-react";
import { motion, AnimatePresence } from "framer-motion";
import { cn } from "@/lib/utils";
import { translations } from "@/lib/i18n";
import Fuse from 'fuse.js';
import { toast } from "sonner";
import * as OTPAuth from "otpauth";

import EntryDetail from "../components/EntryDetail";
import CreateEntry from "../components/CreateEntry";
import Settings from "../components/Settings";
import { CATEGORIES } from "@/components/CategorySelector";

type ViewState = "list" | "favorites" | "trash" | "create" | "detail" | "settings";

export default function Dashboard() {
    const entries = useAppStore((state) => state.entries);
    const trashEntries = useAppStore((state) => state.trashEntries);
    const setEntries = useAppStore((state) => state.setEntries);
    const setTrashEntries = useAppStore((state) => state.setTrashEntries);
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const language = useAppStore((state) => state.language);

    const [loading, setLoading] = useState(false);
    const [view, setView] = useState<ViewState>("list");
    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [searchQuery, setSearchQuery] = useState("");
    const [selectedCategory, setSelectedCategory] = useState<string | null>(null);

    const searchInputRef = useRef<HTMLInputElement>(null);

    useEffect(() => {
        const handleKeyDown = (e: KeyboardEvent) => {
            if ((e.metaKey || e.ctrlKey) && e.key === 'f') {
                e.preventDefault();
                searchInputRef.current?.focus();
            }
            if ((e.metaKey || e.ctrlKey) && e.key === 'n') {
                e.preventDefault();
                if (view !== "trash") setView("create");
            }
            if (e.key === 'Escape') {
                if (selectedId) {
                    setSelectedId(null);
                    setView("list");
                } else if (view === "create" || view === "settings" || view === "favorites") {
                    setView("list");
                } else if (searchQuery) {
                    setSearchQuery("");
                }
            }
        };

        window.addEventListener('keydown', handleKeyDown);
        return () => window.removeEventListener('keydown', handleKeyDown);
    }, [view, selectedId, searchQuery]);

    const t = translations[language];

    const fetchEntries = async () => {
        setLoading(true);
        try {
            if (view === "trash") {
                const data = await invoke("get_trash_entries");
                let trash = data as VaultEntry[];
                if (searchQuery) {
                    const fuse = new Fuse(trash, {
                        keys: ['title', 'username', 'url'],
                        threshold: 0.4
                    });
                    const result = fuse.search(searchQuery);
                    trash = result.map(u => u.item);
                }
                setTrashEntries(trash);
            } else {
                const data = await invoke("get_entries");
                let filtered = data as VaultEntry[];

                if (view === "favorites") {
                    filtered = filtered.filter(e => e.is_favorite);
                }

                if (selectedCategory && view !== "favorites") {
                    filtered = filtered.filter(e => e.category === selectedCategory);
                }

                if (searchQuery) {
                    const fuse = new Fuse(filtered, {
                        keys: ['title', 'username', 'url'],
                        threshold: 0.4
                    });
                    const result = fuse.search(searchQuery);
                    filtered = result.map(r => r.item);
                }
                setEntries(filtered);
            }
        } catch (e) {
            console.error(e);
        } finally {
            setLoading(false);
        }
    };

    useEffect(() => {
        if (view === "list" || view === "favorites" || view === "trash") {
            fetchEntries();
        }
    }, [view, searchQuery, selectedCategory]);

    const handleLogout = async () => {
        try {
            await invoke("logout");
        } catch (e) {
            console.error("Logout failed", e);
        }
        setAuthenticated(false);
    };

    const copyToClipboard = async (text: string, label: string) => {
        try {
            await writeText(text);
            toast.success(`${label} copied`, { duration: 1500 });
        } catch (err) {
            console.error('Failed to copy', err);
            toast.error(`Failed to copy ${label}`);
        }
    };

    const handleCopyUsername = (e: React.MouseEvent, username: string) => {
        e.stopPropagation();
        copyToClipboard(username, "Username");
    };

    const handleCopyURL = (e: React.MouseEvent, url: string) => {
        e.stopPropagation();
        copyToClipboard(url, "URL");
    };

    const handleCopyPassword = async (e: React.MouseEvent, id: string) => {
        e.stopPropagation();
        try {
            const detail: any = await invoke("get_entry", { id });
            if (detail && detail.password_decrypted) {
                await copyToClipboard(detail.password_decrypted, "Password");
            }
        } catch (err) {
            console.error(err);
            toast.error("Failed to fetch password");
        }
    };

    const handleCopyTOTP = async (e: React.MouseEvent, id: string) => {
        e.stopPropagation();
        try {
            const detail: any = await invoke("get_entry", { id });
            if (detail && detail.totp_secret_decrypted) {
                const totp = new OTPAuth.TOTP({
                    secret: OTPAuth.Secret.fromBase32(detail.totp_secret_decrypted),
                    algorithm: 'SHA1',
                    digits: 6,
                    period: 30
                });
                const token = totp.generate();
                await copyToClipboard(token, "2FA Code");
            } else {
                toast.info("No 2FA configured for this entry");
            }
        } catch (err) {
            console.error(err);
            toast.error("Failed to generate 2FA code");
        }
    };

    const currentList = view === "trash" ? trashEntries : entries;

    return (
        <div className="flex h-screen bg-background overflow-hidden font-sans text-foreground text-sm">
            <div className="w-64 flex-shrink-0 bg-secondary/30 backdrop-blur-2xl border-r border-border/50 flex flex-col pt-3 select-none z-20">
                <div data-tauri-drag-region className="h-6 mb-4" />

                <div className="flex-1 px-3 space-y-6 overflow-y-auto">
                    <div className="space-y-1">
                        <div className="px-3 text-[10px] font-bold text-muted-foreground/60 tracking-wider mb-2 uppercase">{t.sidebar.library}</div>
                        <Button
                            variant="ghost"
                            className={cn(
                                "w-full justify-start h-8 rounded-lg px-3 font-medium transition-all duration-200 text-sm",
                                view === "list" && !selectedCategory ? "bg-primary/10 text-primary" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                            )}
                            onClick={() => { setView("list"); setSelectedCategory(null); setSelectedId(null); }}
                        >
                            <Lock className="mr-2.5 h-4 w-4" /> {t.sidebar.all_items}
                        </Button>
                        <Button
                            variant="ghost"
                            className={cn(
                                "w-full justify-start h-8 rounded-lg px-3 font-medium transition-all duration-200 text-sm",
                                view === "favorites" ? "bg-primary/10 text-primary" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                            )}
                            onClick={() => { setView("favorites"); setSelectedCategory(null); setSelectedId(null); }}
                        >
                            <Star className="mr-2.5 h-4 w-4" /> {t.sidebar.favorites}
                        </Button>
                        <Button
                            variant="ghost"
                            className={cn(
                                "w-full justify-start h-8 rounded-lg px-3 font-medium transition-all duration-200 text-sm",
                                view === "trash" ? "bg-destructive/10 text-destructive" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                            )}
                            onClick={() => { setView("trash"); setSelectedId(null); }}
                        >
                            <Trash2 className="mr-2.5 h-4 w-4" /> {t.sidebar.trash}
                        </Button>
                    </div>

                    <div className="space-y-1">
                        <div className="px-3 text-[10px] font-bold text-muted-foreground/60 tracking-wider mb-2 uppercase">{t.sidebar.categories}</div>
                        <div className="space-y-0.5">
                            {CATEGORIES.map(cat => {
                                const Icon = cat.icon;
                                // @ts-ignore
                                const label = t.create[cat.labelKey];
                                return (
                                    <Button
                                        key={cat.id}
                                        variant="ghost"
                                        className={cn(
                                            "w-full justify-start h-8 rounded-lg px-3 text-sm",
                                            (selectedCategory === cat.id && view === "list") ? "bg-primary/10 text-primary font-medium" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                                        )}
                                        onClick={() => { setSelectedCategory(cat.id); setView("list"); setSelectedId(null); }}
                                    >
                                        <Icon className="mr-2.5 h-4 w-4 opacity-70" />
                                        {label}
                                    </Button>
                                )
                            })}
                        </div>
                    </div>
                </div>

                <div className="p-3 border-t border-border/40 space-y-1 bg-secondary/10">
                    <Button
                        variant="ghost"
                        className={cn(
                            "w-full justify-start h-8 rounded-lg px-3 font-medium transition-all duration-200 text-sm",
                            view === "settings" ? "bg-primary/10 text-primary" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                        )}
                        onClick={() => { setView("settings"); setSelectedId(null); }}
                    >
                        <SettingsIcon className="mr-2.5 h-4 w-4" /> {t.sidebar.settings}
                    </Button>
                    <Button variant="ghost" className="w-full justify-start h-8 px-3 text-sm text-muted-foreground hover:text-destructive hover:bg-destructive/10 transition-all rounded-lg" onClick={handleLogout}>
                        <LogOut className="mr-2.5 h-4 w-4" /> {t.sidebar.lock_vault}
                    </Button>
                </div>
            </div>

            <div className="flex-1 flex flex-col bg-background/50 relative overflow-hidden">
                <header className="h-16 border-b border-border/40 flex items-center justify-between px-6 bg-background/80 backdrop-blur-xl sticky top-0 z-20">
                    <div data-tauri-drag-region className="absolute inset-0 z-0" />

                    <div className="flex items-center space-x-3 relative z-10 pointer-events-none">
                        <h1 className="text-xl font-bold tracking-tight text-foreground/90 pointer-events-auto">
                            {view === "list" && !selectedCategory && t.dashboard.header_all}
                            {view === "list" && selectedCategory && (() => {
                                const cat = CATEGORIES.find(c => c.id === selectedCategory);
                                // @ts-ignore
                                return cat ? t.create[cat.labelKey] : "";
                            })()}
                            {view === "favorites" && t.dashboard.header_favorites}
                            {view === "trash" && t.dashboard.header_trash}
                            {view === "create" && t.dashboard.header_new}
                            {view === "detail" && t.dashboard.header_detail}
                            {view === "settings" && t.dashboard.header_settings}
                        </h1>
                    </div>

                    <div className="flex items-center space-x-3 relative z-10">
                        {(view === "list" || view === "favorites" || view === "trash") && (
                             <div className="relative group">
                                <Search className="absolute left-3 top-1/2 -translate-y-1/2 h-4 w-4 text-muted-foreground/70 group-focus-within:text-primary transition-colors" />
                                <Input
                                    ref={searchInputRef}
                                    placeholder={t.dashboard.search_placeholder}
                                    className="w-64 pl-9 h-9 bg-secondary/40 border-transparent focus:bg-background rounded-lg text-sm transition-colors-smooth shadow-sm focus-visible:ring-2 focus-visible:ring-primary/20 hover:bg-secondary/60"
                                    value={searchQuery}
                                    onChange={e => setSearchQuery(e.target.value)}
                                />
                            </div>
                        )}
                         <Button
                             size="sm"
                             className="h-9 px-4 rounded-lg shadow-sm bg-primary text-primary-foreground hover:bg-primary/90 hover:shadow-md transition-colors-smooth text-sm font-medium"
                             onClick={() => setView("create")}
                             disabled={view === "create" || view === "trash"}
                         >
                             <Plus className="mr-1.5 h-4 w-4" /> {t.dashboard.button_new}
                         </Button>
                    </div>
                </header>

                <div className="flex-1 overflow-auto p-6 scroll-smooth">
                    <AnimatePresence mode="wait">
                        {(view === "list" || view === "favorites" || view === "trash") && (
                            <motion.div
                                key="list"
                                initial={{ opacity: 0, y: 10 }}
                                animate={{ opacity: 1, y: 0 }}
                                exit={{ opacity: 0, y: -10 }}
                                transition={{ duration: 0.2 }}
                                className="grid gap-2"
                            >
                                {currentList.map((entry, index) => (
                                     <motion.div
                                        key={entry.id}
                                        initial={{ opacity: 0, y: 10 }}
                                        animate={{ opacity: 1, y: 0 }}
                                        transition={{ delay: index * 0.03 }}
                                        className={cn(
                                            "group flex items-center bg-card hover:bg-accent/40 border border-border hover:border-primary/30 rounded-xl p-3 transition-colors-smooth cursor-pointer shadow-sm hover:shadow-md",
                                            entry.is_favorite && "bg-yellow-500/5 hover:bg-yellow-500/10 border-yellow-500/20"
                                        )}
                                        onClick={() => {
                                            setSelectedId(entry.id);
                                            setView("detail");
                                        }}
                                    >
                                        <div className="h-12 w-12 shrink-0 flex items-center justify-center rounded-xl bg-gradient-to-br from-secondary to-secondary/50 text-foreground/70 group-hover:from-primary/20 group-hover:to-primary/5 group-hover:text-primary transition-all mr-4 shadow-inner ring-1 ring-inset ring-white/10">
                                            {(() => {
                                                const cat = CATEGORIES.find(c => c.id === (entry.category || 'login'));
                                                const Icon = cat ? cat.icon : CATEGORIES[0].icon;
                                                return <Icon className="h-6 w-6" />;
                                            })()}
                                        </div>

                                        <div className="flex-1 min-w-0 flex flex-col justify-center gap-1">
                                            <div className="flex items-center">
                                                <h3 className="font-semibold text-base text-foreground truncate">{entry.title}</h3>
                                                {entry.is_favorite && <Star className="h-3.5 w-3.5 text-yellow-500 fill-yellow-500 ml-2" />}
                                            </div>
                                            <div className="flex items-center text-sm text-muted-foreground">
                                                <span className="truncate max-w-[150px] font-medium opacity-80">{entry.username || "—"}</span>
                                                {entry.url && <span className="mx-2 opacity-30">•</span>}
                                                {entry.url && <span className="truncate max-w-[200px] opacity-60 hover:opacity-100 transition-opacity">{entry.url}</span>}
                                            </div>
                                        </div>

                                         <div className="flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity pl-4">
                                            {entry.username && (
                                                <Button variant="ghost" size="icon" className="h-8 w-8 text-muted-foreground hover:text-foreground hover:bg-background/80 rounded-lg cursor-pointer" onClick={(e) => handleCopyUsername(e, entry.username!)} title={t.dashboard?.copy_username || "Copy Username"}>
                                                    <User className="h-4 w-4" />
                                                </Button>
                                            )}
                                            <Button variant="ghost" size="icon" className="h-8 w-8 text-muted-foreground hover:text-foreground hover:bg-background/80 rounded-lg cursor-pointer" onClick={(e) => handleCopyPassword(e, entry.id)} title={t.dashboard?.copy_password || "Copy Password"}>
                                                <Key className="h-4 w-4" />
                                            </Button>
                                            <Button variant="ghost" size="icon" className="h-8 w-8 text-muted-foreground hover:text-foreground hover:bg-background/80 rounded-lg cursor-pointer" onClick={(e) => handleCopyTOTP(e, entry.id)} title={t.dashboard?.copy_totp || "Copy 2FA"}>
                                                <Smartphone className="h-4 w-4" />
                                            </Button>
                                            {entry.url && (
                                                <Button variant="ghost" size="icon" className="h-8 w-8 text-muted-foreground hover:text-foreground hover:bg-background/80 rounded-lg cursor-pointer" onClick={(e) => handleCopyURL(e, entry.url!)} title={t.dashboard?.copy_url || "Copy URL"}>
                                                    <Copy className="h-4 w-4" />
                                                </Button>
                                            )}
                                        </div>
                                    </motion.div>
                                ))}
                                {currentList.length === 0 && !loading && (
                                    <div className="flex-1 flex flex-col items-center justify-center py-32 text-muted-foreground/40">
                                        <div className="h-20 w-20 bg-secondary/50 rounded-2xl flex items-center justify-center mb-6">
                                            {view === "trash" ? <Trash2 className="h-10 w-10" /> : <ListIcon className="h-10 w-10" />}
                                        </div>
                                        <p className="text-lg font-medium">{view === "trash" ? t.dashboard.empty_trash : t.dashboard.no_items}</p>
                                    </div>
                                )}
                            </motion.div>
                        )}

                        {view === "create" && (
                            <motion.div
                                key="create"
                                initial={{ opacity: 0, x: 20 }}
                                animate={{ opacity: 1, x: 0 }}
                                exit={{ opacity: 0, x: -20 }}
                                transition={{ duration: 0.2 }}
                                className="max-w-3xl mx-auto"
                            >
                                <CreateEntry onBack={() => setView("list")} onSuccess={() => setView("list")} />
                            </motion.div>
                        )}

                        {view === "detail" && selectedId && (
                            <motion.div
                                key="detail"
                                initial={{ opacity: 0, x: 20 }}
                                animate={{ opacity: 1, x: 0 }}
                                exit={{ opacity: 0, x: -20 }}
                                transition={{ duration: 0.2 }}
                                className="max-w-3xl mx-auto h-full"
                            >
                                <EntryDetail
                                    id={selectedId}
                                    onBack={() => {
                                        setSelectedId(null);
                                        setView("list");
                                    }}
                                    onDelete={() => {
                                        setSelectedId(null);
                                        setView("list");
                                    }}
                                />
                            </motion.div>
                        )}

                        {view === "settings" && (
                            <motion.div
                                key="settings"
                                initial={{ opacity: 0, scale: 0.98 }}
                                animate={{ opacity: 1, scale: 1 }}
                                exit={{ opacity: 0, scale: 0.98 }}
                                transition={{ duration: 0.2 }}
                                className="p-4"
                            >
                                <Settings />
                            </motion.div>
                        )}
                    </AnimatePresence>
                </div>
            </div>
        </div>
    );
}