import { useEffect, useState, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useAppStore, VaultEntry } from "../store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Plus, Search, Settings as SettingsIcon, LogOut, User, Key, Copy, Smartphone, Star, Trash2, Inbox } from "lucide-react";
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
            if ((e.metaKey || e.ctrlKey) && (e.key === 'k' || e.key === 'f')) {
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
                    const fuse = new Fuse(trash, { keys: ['title', 'username', 'url'], threshold: 0.4 });
                    trash = fuse.search(searchQuery).map(u => u.item);
                }
                setTrashEntries(trash);
            } else {
                const data = await invoke("get_entries");
                let filtered = data as VaultEntry[];
                if (view === "favorites") filtered = filtered.filter(e => e.is_favorite);
                if (selectedCategory && view !== "favorites") filtered = filtered.filter(e => e.category === selectedCategory);
                if (searchQuery) {
                    const fuse = new Fuse(filtered, { keys: ['title', 'username', 'url'], threshold: 0.4 });
                    filtered = fuse.search(searchQuery).map(r => r.item);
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
        try { await invoke("logout"); } catch (e) { console.error("Logout failed", e); }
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

    const handleCopyUsername = (e: React.MouseEvent, username: string) => { e.stopPropagation(); copyToClipboard(username, "Username"); };
    const handleCopyURL = (e: React.MouseEvent, url: string) => { e.stopPropagation(); copyToClipboard(url, "URL"); };

    const handleCopyPassword = async (e: React.MouseEvent, id: string) => {
        e.stopPropagation();
        try {
            const detail: any = await invoke("get_entry", { id });
            if (detail?.password_decrypted) await copyToClipboard(detail.password_decrypted, "Password");
        } catch (err) {
            console.error(err);
            toast.error("Failed to fetch password");
        }
    };

    const handleCopyTOTP = async (e: React.MouseEvent, id: string) => {
        e.stopPropagation();
        try {
            const detail: any = await invoke("get_entry", { id });
            if (detail?.totp_secret_decrypted) {
                const totp = new OTPAuth.TOTP({
                    secret: OTPAuth.Secret.fromBase32(detail.totp_secret_decrypted),
                    algorithm: 'SHA1', digits: 6, period: 30
                });
                await copyToClipboard(totp.generate(), "2FA Code");
            } else {
                toast.info("No 2FA configured for this entry");
            }
        } catch (err) {
            console.error(err);
            toast.error("Failed to generate 2FA code");
        }
    };

    const currentList = view === "trash" ? trashEntries : entries;
    const isMac = typeof navigator !== "undefined" && /Mac/i.test(navigator.userAgent);

    const navItem = (active: boolean, danger = false) =>
        cn(
            "w-full justify-start h-8 rounded-md px-2.5 text-[13px] font-normal gap-2.5",
            active
                ? danger
                    ? "bg-destructive/10 text-destructive font-medium"
                    : "bg-brand-soft text-brand font-medium"
                : "text-muted-foreground hover:text-foreground hover:bg-accent"
        );

    return (
        <div className="flex h-screen bg-background overflow-hidden font-sans text-foreground">
            <aside className="w-60 flex-shrink-0 bg-sidebar border-r border-border flex flex-col select-none">
                <div data-tauri-drag-region className="h-11 flex items-center px-4">
                    <div className="flex items-center gap-2 pointer-events-none">
                        <div className="h-5 w-5 rounded-[5px] bg-foreground flex items-center justify-center">
                            <span className="text-background text-[10px] font-bold tracking-tight">G</span>
                        </div>
                        <span className="text-[13px] font-semibold tracking-tight">Glyph</span>
                    </div>
                </div>

                <div className="flex-1 px-2 overflow-y-auto pb-2">
                    <div className="space-y-0.5 mt-1">
                        <Button variant="ghost" className={navItem(view === "list" && !selectedCategory)} onClick={() => { setView("list"); setSelectedCategory(null); setSelectedId(null); }}>
                            <Inbox className="h-4 w-4" /> {t.sidebar.all_items}
                        </Button>
                        <Button variant="ghost" className={navItem(view === "favorites")} onClick={() => { setView("favorites"); setSelectedCategory(null); setSelectedId(null); }}>
                            <Star className="h-4 w-4" /> {t.sidebar.favorites}
                        </Button>
                        <Button variant="ghost" className={navItem(view === "trash", true)} onClick={() => { setView("trash"); setSelectedId(null); }}>
                            <Trash2 className="h-4 w-4" /> {t.sidebar.trash}
                        </Button>
                    </div>

                    <div className="mt-6 space-y-0.5">
                        <div className="px-2.5 mb-1.5 text-[11px] font-medium uppercase tracking-wider text-muted-foreground/70">{t.sidebar.categories}</div>
                        {CATEGORIES.map(cat => {
                            const Icon = cat.icon;
                            // @ts-ignore
                            const label = t.create[cat.labelKey];
                            const active = selectedCategory === cat.id && view === "list";
                            return (
                                <Button key={cat.id} variant="ghost" className={navItem(active)} onClick={() => { setSelectedCategory(cat.id); setView("list"); setSelectedId(null); }}>
                                    <Icon className="h-4 w-4" />
                                    {label}
                                </Button>
                            );
                        })}
                    </div>
                </div>

                <div className="p-2 border-t border-border space-y-0.5">
                    <Button variant="ghost" className={navItem(view === "settings")} onClick={() => { setView("settings"); setSelectedId(null); }}>
                        <SettingsIcon className="h-4 w-4" /> {t.sidebar.settings}
                    </Button>
                    <Button variant="ghost" className={cn(navItem(false), "hover:text-destructive hover:bg-destructive/10")} onClick={handleLogout}>
                        <LogOut className="h-4 w-4" /> {t.sidebar.lock_vault}
                    </Button>
                </div>
            </aside>

            <div className="flex-1 flex flex-col bg-background relative overflow-hidden">
                <header className="h-14 border-b border-border flex items-center justify-between px-5">
                    <div data-tauri-drag-region className="absolute inset-0 z-0" />

                    <div className="flex items-center relative z-10 pointer-events-none">
                        <h1 className="text-[16px] font-semibold tracking-tight text-foreground pointer-events-auto">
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
                        {(view === "list" || view === "favorites" || view === "trash") && currentList.length > 0 && !loading && (
                            <span className="ml-2.5 text-[12px] text-muted-foreground pointer-events-auto">{currentList.length}</span>
                        )}
                    </div>

                    <div className="flex items-center gap-2.5 relative z-10">
                        {(view === "list" || view === "favorites" || view === "trash") && (
                            <div className="relative">
                                <Search className="absolute left-3 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground/60" />
                                <Input
                                    ref={searchInputRef}
                                    placeholder={t.dashboard.search_placeholder}
                                    className="w-64 pl-9 pr-14 h-9 text-[13px] bg-muted/60 border-transparent focus-visible:bg-background focus-visible:border-border"
                                    value={searchQuery}
                                    onChange={e => setSearchQuery(e.target.value)}
                                />
                                <kbd className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[10px] text-muted-foreground/70 pointer-events-none font-mono tracking-tight">
                                    {isMac ? "⌘K" : "Ctrl K"}
                                </kbd>
                            </div>
                        )}
                        <Button
                            size="sm"
                            className="h-9 px-3.5 text-[13px]"
                            onClick={() => setView("create")}
                            disabled={view === "create" || view === "trash"}
                        >
                            <Plus className="mr-1 h-3.5 w-3.5" /> {t.dashboard.button_new}
                        </Button>
                    </div>
                </header>

                <div className="flex-1 overflow-auto">
                    <AnimatePresence mode="wait">
                        {(view === "list" || view === "favorites" || view === "trash") && (
                            <motion.div
                                key="list"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.15 }}
                            >
                                {currentList.map((entry) => (
                                    <div
                                        key={entry.id}
                                        className="group flex items-center px-5 h-16 cursor-pointer hover:bg-muted/50 transition-colors border-b border-border/60"
                                        onClick={() => { setSelectedId(entry.id); setView("detail"); }}
                                    >
                                        <div className="h-9 w-9 shrink-0 flex items-center justify-center rounded-lg bg-muted text-foreground/70 mr-3.5">
                                            {(() => {
                                                const cat = CATEGORIES.find(c => c.id === (entry.category || 'login'));
                                                const Icon = cat ? cat.icon : CATEGORIES[0].icon;
                                                return <Icon className="h-4 w-4" />;
                                            })()}
                                        </div>

                                        <div className="flex-1 min-w-0">
                                            <div className="flex items-center gap-1.5">
                                                <span className="text-[14px] font-medium text-foreground truncate">{entry.title}</span>
                                                {entry.is_favorite && <Star className="h-3 w-3 text-brand fill-brand shrink-0" />}
                                            </div>
                                            <div className="text-[12.5px] text-muted-foreground truncate mt-0.5">
                                                {entry.username || entry.url || "—"}
                                            </div>
                                        </div>

                                        <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity">
                                            {entry.username && (
                                                <Button variant="ghost" size="icon" className="h-7 w-7 text-muted-foreground hover:text-foreground" onClick={(e) => handleCopyUsername(e, entry.username!)} title={t.dashboard?.copy_username || "Copy Username"}>
                                                    <User className="h-3.5 w-3.5" />
                                                </Button>
                                            )}
                                            <Button variant="ghost" size="icon" className="h-7 w-7 text-muted-foreground hover:text-foreground" onClick={(e) => handleCopyPassword(e, entry.id)} title={t.dashboard?.copy_password || "Copy Password"}>
                                                <Key className="h-3.5 w-3.5" />
                                            </Button>
                                            <Button variant="ghost" size="icon" className="h-7 w-7 text-muted-foreground hover:text-foreground" onClick={(e) => handleCopyTOTP(e, entry.id)} title={t.dashboard?.copy_totp || "Copy 2FA"}>
                                                <Smartphone className="h-3.5 w-3.5" />
                                            </Button>
                                            {entry.url && (
                                                <Button variant="ghost" size="icon" className="h-7 w-7 text-muted-foreground hover:text-foreground" onClick={(e) => handleCopyURL(e, entry.url!)} title={t.dashboard?.copy_url || "Copy URL"}>
                                                    <Copy className="h-3.5 w-3.5" />
                                                </Button>
                                            )}
                                        </div>
                                    </div>
                                ))}
                                {currentList.length === 0 && !loading && (
                                    <div className="flex flex-col items-center justify-center py-32 text-muted-foreground">
                                        <div className="h-12 w-12 rounded-xl bg-muted flex items-center justify-center mb-3">
                                            {view === "trash" ? <Trash2 className="h-5 w-5 text-muted-foreground/60" /> : <Inbox className="h-5 w-5 text-muted-foreground/60" />}
                                        </div>
                                        <p className="text-[13px]">{view === "trash" ? t.dashboard.empty_trash : t.dashboard.no_items}</p>
                                    </div>
                                )}
                            </motion.div>
                        )}

                        {view === "create" && (
                            <motion.div
                                key="create"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.15 }}
                                className="max-w-2xl mx-auto px-6 py-7"
                            >
                                <CreateEntry onBack={() => setView("list")} onSuccess={() => setView("list")} />
                            </motion.div>
                        )}

                        {view === "detail" && selectedId && (
                            <motion.div
                                key="detail"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.15 }}
                                className="max-w-2xl mx-auto px-6 py-7 h-full"
                            >
                                <EntryDetail
                                    id={selectedId}
                                    onBack={() => { setSelectedId(null); setView("list"); }}
                                    onDelete={() => { setSelectedId(null); setView("list"); }}
                                />
                            </motion.div>
                        )}

                        {view === "settings" && (
                            <motion.div
                                key="settings"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.15 }}
                                className="px-6 py-7"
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
