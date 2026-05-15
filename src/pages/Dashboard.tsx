import { useEffect, useState, useRef, useMemo } from "react";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useAppStore, VaultEntry } from "../store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Plus, Search, Settings as SettingsIcon, LogOut, User, Key, Copy, Smartphone, Star, Trash2, Inbox } from "lucide-react";
import { motion, AnimatePresence } from "framer-motion";
import { cn } from "@/lib/utils";
import { translations } from "@/lib/i18n";
import { avatarFor } from "@/lib/avatar";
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
    const [allEntries, setAllEntries] = useState<VaultEntry[]>([]);

    const searchInputRef = useRef<HTMLInputElement>(null);

    useEffect(() => {
        const handleKeyDown = (e: KeyboardEvent) => {
            const cmdOrCtrl = e.metaKey || e.ctrlKey;
            const key = e.key.toLowerCase();

            if (cmdOrCtrl && (key === 'k' || key === 'f')) {
                e.preventDefault();
                e.stopPropagation();
                if (view !== "list" && view !== "favorites" && view !== "trash") {
                    setView("list");
                    setSelectedId(null);
                }
                requestAnimationFrame(() => {
                    searchInputRef.current?.focus();
                    searchInputRef.current?.select();
                });
                return;
            }
            if (cmdOrCtrl && key === 'n') {
                e.preventDefault();
                if (view !== "trash") setView("create");
                return;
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
                const all = data as VaultEntry[];
                setAllEntries(all);
                let filtered = all;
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

    const counts = useMemo(() => {
        const byCategory: Record<string, number> = {};
        let favs = 0;
        for (const e of allEntries) {
            const c = e.category || 'login';
            byCategory[c] = (byCategory[c] || 0) + 1;
            if (e.is_favorite) favs++;
        }
        return { total: allEntries.length, favs, byCategory };
    }, [allEntries]);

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

    const navBtn = (active: boolean, danger = false) =>
        cn(
            "w-full flex items-center justify-between h-7 rounded-md px-2 text-[13px] gap-2 transition-colors",
            active
                ? danger
                    ? "bg-destructive/12 text-destructive font-medium"
                    : "bg-brand-soft text-brand font-medium"
                : "text-muted-foreground hover:text-foreground hover:bg-accent/70"
        );

    const NavItem = ({ icon: Icon, label, count, active, danger, onClick }: { icon: any; label: string; count?: number; active: boolean; danger?: boolean; onClick: () => void }) => (
        <button className={navBtn(active, danger)} onClick={onClick}>
            <span className="flex items-center gap-2 min-w-0">
                <Icon className="h-3.5 w-3.5 shrink-0" />
                <span className="truncate">{label}</span>
            </span>
            {count !== undefined && count > 0 && (
                <span className={cn("text-[11px] font-mono tabular-nums shrink-0", active ? "" : "text-muted-foreground/70")}>{count}</span>
            )}
        </button>
    );

    return (
        <div className="flex h-screen bg-background overflow-hidden font-sans text-foreground">
            <aside className="w-[220px] flex-shrink-0 bg-sidebar border-r border-border flex flex-col select-none">
                <div data-tauri-drag-region className="h-12 shrink-0" />

                <div className="flex-1 px-2.5 overflow-y-auto pb-2">
                    <div className="space-y-px">
                        <NavItem icon={Inbox} label={t.sidebar.all_items} count={counts.total} active={view === "list" && !selectedCategory} onClick={() => { setView("list"); setSelectedCategory(null); setSelectedId(null); }} />
                        <NavItem icon={Star} label={t.sidebar.favorites} count={counts.favs} active={view === "favorites"} onClick={() => { setView("favorites"); setSelectedCategory(null); setSelectedId(null); }} />
                        <NavItem icon={Trash2} label={t.sidebar.trash} active={view === "trash"} danger onClick={() => { setView("trash"); setSelectedId(null); }} />
                    </div>

                    <div className="mt-5">
                        <div className="px-2 mb-1 text-[10.5px] font-medium uppercase tracking-wider text-muted-foreground/60">{t.sidebar.categories}</div>
                        <div className="space-y-px">
                            {CATEGORIES.map(cat => {
                                const Icon = cat.icon;
                                // @ts-ignore
                                const label = t.create[cat.labelKey];
                                const active = selectedCategory === cat.id && view === "list";
                                return (
                                    <NavItem
                                        key={cat.id}
                                        icon={Icon}
                                        label={label}
                                        count={counts.byCategory[cat.id]}
                                        active={active}
                                        onClick={() => { setSelectedCategory(cat.id); setView("list"); setSelectedId(null); }}
                                    />
                                );
                            })}
                        </div>
                    </div>
                </div>

                <div className="px-2.5 py-2 border-t border-border space-y-px">
                    <NavItem icon={SettingsIcon} label={t.sidebar.settings} active={view === "settings"} onClick={() => { setView("settings"); setSelectedId(null); }} />
                    <button className={cn(navBtn(false), "hover:text-destructive hover:bg-destructive/10")} onClick={handleLogout}>
                        <span className="flex items-center gap-2 min-w-0">
                            <LogOut className="h-3.5 w-3.5 shrink-0" />
                            <span className="truncate">{t.sidebar.lock_vault}</span>
                        </span>
                    </button>
                </div>
            </aside>

            <div className="flex-1 flex flex-col bg-background relative overflow-hidden">
                <header className="relative h-12 border-b border-border flex items-center justify-between px-5 shrink-0">
                    <div data-tauri-drag-region className="absolute inset-0 z-0" />

                    <div className="flex items-baseline gap-2 relative z-10 pointer-events-none">
                        <h1 className="text-[15px] font-semibold tracking-tight text-foreground pointer-events-auto">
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

                    <div className="flex items-center gap-2 relative z-10">
                        {(view === "list" || view === "favorites" || view === "trash") && (
                            <div className="relative">
                                <Search className="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground/60" />
                                <Input
                                    ref={searchInputRef}
                                    placeholder={t.dashboard.search_placeholder}
                                    className="w-56 pl-8 pr-12 h-8 text-[13px] bg-muted/60 border-transparent focus-visible:bg-background focus-visible:border-border"
                                    value={searchQuery}
                                    onChange={e => setSearchQuery(e.target.value)}
                                />
                                <kbd className="absolute right-2 top-1/2 -translate-y-1/2 text-[10px] text-muted-foreground/70 pointer-events-none font-mono tracking-tight">
                                    {isMac ? "⌘K" : "Ctrl K"}
                                </kbd>
                            </div>
                        )}
                        <Button
                            size="sm"
                            className="h-8 px-3 text-[12.5px]"
                            onClick={() => setView("create")}
                            disabled={view === "create" || view === "trash"}
                            title="⌘N"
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
                                transition={{ duration: 0.12 }}
                            >
                                {currentList.map((entry) => {
                                    const av = avatarFor(entry.title);
                                    const stop = (e: React.MouseEvent) => e.stopPropagation();
                                    return (
                                        <div
                                            key={entry.id}
                                            className="group flex items-center px-4 h-12 cursor-pointer hover:bg-muted/60 transition-colors border-b border-border/50"
                                            onClick={() => { setSelectedId(entry.id); setView("detail"); }}
                                        >
                                            <div
                                                className="h-7 w-7 shrink-0 flex items-center justify-center rounded-md text-[12px] font-semibold mr-3"
                                                style={av.style}
                                            >
                                                {av.letter}
                                            </div>

                                            <div className="flex-1 min-w-0 flex items-baseline gap-2">
                                                <span className="text-[13.5px] font-medium text-foreground truncate">{entry.title}</span>
                                                {entry.is_favorite && <Star className="h-3 w-3 text-brand fill-brand shrink-0 self-center" />}
                                                <span className="text-[12.5px] text-muted-foreground truncate flex-1">
                                                    {entry.username || entry.url || ""}
                                                </span>
                                            </div>

                                            <div
                                                className="flex items-center gap-0 shrink-0 ml-2"
                                                onMouseDown={stop}
                                                onPointerDown={stop}
                                            >
                                                {entry.username && (
                                                    <button
                                                        type="button"
                                                        className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                        onClick={(e) => handleCopyUsername(e, entry.username!)}
                                                        title={t.dashboard?.copy_username || "Copy Username"}
                                                    >
                                                        <User className="h-3.5 w-3.5" />
                                                    </button>
                                                )}
                                                <button
                                                    type="button"
                                                    className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                    onClick={(e) => handleCopyPassword(e, entry.id)}
                                                    title={t.dashboard?.copy_password || "Copy Password"}
                                                >
                                                    <Key className="h-3.5 w-3.5" />
                                                </button>
                                                <button
                                                    type="button"
                                                    className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                    onClick={(e) => handleCopyTOTP(e, entry.id)}
                                                    title={t.dashboard?.copy_totp || "Copy 2FA"}
                                                >
                                                    <Smartphone className="h-3.5 w-3.5" />
                                                </button>
                                                {entry.url && (
                                                    <button
                                                        type="button"
                                                        className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                        onClick={(e) => handleCopyURL(e, entry.url!)}
                                                        title={t.dashboard?.copy_url || "Copy URL"}
                                                    >
                                                        <Copy className="h-3.5 w-3.5" />
                                                    </button>
                                                )}
                                            </div>
                                        </div>
                                    );
                                })}
                                {currentList.length === 0 && !loading && (
                                    <div className="flex flex-col items-center justify-center py-24 text-muted-foreground">
                                        <div className="h-10 w-10 rounded-lg bg-muted flex items-center justify-center mb-3">
                                            {view === "trash" ? <Trash2 className="h-4 w-4 text-muted-foreground/60" /> : <Inbox className="h-4 w-4 text-muted-foreground/60" />}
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
                                transition={{ duration: 0.12 }}
                                className="max-w-xl mx-auto px-6 py-6"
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
                                transition={{ duration: 0.12 }}
                                className="max-w-xl mx-auto px-6 py-6 h-full"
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
                                transition={{ duration: 0.12 }}
                                className="px-6 py-6"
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
