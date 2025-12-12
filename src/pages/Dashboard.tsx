import { useEffect, useState, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore, VaultEntry } from "../store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Plus, Search, Lock, Settings as SettingsIcon, LogOut, List as ListIcon } from "lucide-react";
import { motion, AnimatePresence } from "framer-motion";
import { cn } from "@/lib/utils";
import { translations } from "@/lib/i18n";
import Fuse from 'fuse.js';

import EntryDetail from "../components/EntryDetail";
import CreateEntry from "../components/CreateEntry";
import Settings from "../components/Settings";
import { CATEGORIES } from "@/components/CategorySelector";
import { Star, Trash2 } from "lucide-react";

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

    // Fetch entries based on current view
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

    const handleLogout = () => {
        setAuthenticated(false);
    };

    const currentList = view === "trash" ? trashEntries : entries;

    return (
        <div className="flex h-screen bg-background overflow-hidden font-sans text-foreground text-sm">
            {/* Sidebar (macOS Source List Style) */}
            <div className="w-56 flex-shrink-0 bg-secondary/20 backdrop-blur-2xl border-r border-border/40 flex flex-col pt-3 select-none">
                {/* Traffic lights spacing - Drag Region */}
                <div data-tauri-drag-region className="h-6 mb-2" />

                <div className="flex-1 px-2 space-y-4">
                    <div className="space-y-0.5">
                        <div className="px-2 text-[10px] font-semibold text-muted-foreground/50 tracking-wider mb-1.5 uppercase">{t.sidebar.library}</div>
                        <Button
                            variant="ghost"
                            className={cn(
                                "w-full justify-start h-7 rounded-[6px] px-2.5 font-medium transition-all duration-200 text-xs",
                                view === "list" && !selectedCategory ? "bg-primary/10 text-primary" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                            )}
                            onClick={() => { setView("list"); setSelectedCategory(null); setSelectedId(null); }}
                        >
                            <Lock className="mr-2 h-3.5 w-3.5" /> {t.sidebar.all_items}
                        </Button>
                        <Button
                            variant="ghost"
                            className={cn(
                                "w-full justify-start h-7 rounded-[6px] px-2.5 font-medium transition-all duration-200 text-xs",
                                view === "favorites" ? "bg-primary/10 text-primary" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                            )}
                            onClick={() => { setView("favorites"); setSelectedCategory(null); setSelectedId(null); }}
                        >
                            <Star className="mr-2 h-3.5 w-3.5" /> {t.sidebar.favorites}
                        </Button>
                        <Button
                            variant="ghost"
                            className={cn(
                                "w-full justify-start h-7 rounded-[6px] px-2.5 font-medium transition-all duration-200 text-xs",
                                view === "trash" ? "bg-destructive/10 text-destructive" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                            )}
                            onClick={() => { setView("trash"); setSelectedId(null); }}
                        >
                            <Trash2 className="mr-2 h-3.5 w-3.5" /> {t.sidebar.trash}
                        </Button>

                        <div className="mt-4 mb-1.5 px-2 text-[10px] font-semibold text-muted-foreground/50 tracking-wider uppercase">{t.sidebar.categories}</div>
                        <div className="space-y-[1px]">
                            {CATEGORIES.map(cat => {
                                const Icon = cat.icon;
                                // @ts-ignore
                                const label = t.create[cat.labelKey];
                                return (
                                    <Button
                                        key={cat.id}
                                        variant="ghost"
                                        className={cn(
                                            "w-full justify-start h-6 rounded-[5px] px-2.5 text-[11px]",
                                            (selectedCategory === cat.id && view === "list") ? "bg-primary/10 text-primary font-medium" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                                        )}
                                        onClick={() => { setSelectedCategory(cat.id); setView("list"); setSelectedId(null); }}
                                    >
                                        <Icon className="mr-2 h-3 w-3" />
                                        {label}
                                    </Button>
                                )
                            })}
                        </div>

                        <div className="pt-4">
                            <Button
                                variant="ghost"
                                className={cn(
                                    "w-full justify-start h-7 rounded-[6px] px-2.5 font-medium transition-all duration-200 text-xs",
                                    view === "settings" ? "bg-primary/10 text-primary" : "text-muted-foreground hover:text-foreground hover:bg-black/5 dark:hover:bg-white/5"
                                )}
                                onClick={() => { setView("settings"); setSelectedId(null); }}
                            >
                                <SettingsIcon className="mr-2 h-3.5 w-3.5" /> {t.sidebar.settings}
                            </Button>
                        </div>
                    </div>
                </div>

                <div className="p-2 border-t border-border/40">
                    <Button variant="ghost" className="w-full justify-start h-7 px-2.5 text-xs text-muted-foreground hover:text-destructive hover:bg-destructive/10 transition-all rounded-[6px]" onClick={handleLogout}>
                        <LogOut className="mr-2 h-3.5 w-3.5" /> {t.sidebar.lock_vault}
                    </Button>
                </div>
            </div>

            {/* Main Content Area */}
            <div className="flex-1 flex flex-col bg-background/50 relative">
                {/* Header / Toolbar */}
                <header className="h-12 border-b border-border/40 flex items-center justify-between px-4 bg-background/80 backdrop-blur-md sticky top-0 z-20 relative">
                    {/* Drag Layer */}
                    <div data-tauri-drag-region className="absolute inset-0 z-0" />

                    <div className="flex items-center space-x-3 relative z-10 pointer-events-none">
                        <h1 className="text-base font-semibold tracking-tight text-foreground/90 pointer-events-auto">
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

                    <div className="flex items-center space-x-2 relative z-10">
                        {(view === "list" || view === "favorites" || view === "trash") && (
                            <div className="relative group">
                                <Search className="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground/70 group-focus-within:text-primary transition-colors" />
                                <Input
                                    ref={searchInputRef}
                                    placeholder={t.dashboard.search_placeholder}
                                    className="w-48 pl-8 h-8 bg-secondary/30 border-transparent focus:bg-background rounded-md text-xs transition-all shadow-sm focus-visible:ring-1 focus-visible:ring-primary/20"
                                    value={searchQuery}
                                    onChange={e => setSearchQuery(e.target.value)}
                                />
                            </div>
                        )}
                        <Button
                            size="sm"
                            className="h-8 px-3 rounded-md shadow-sm bg-primary text-primary-foreground hover:bg-primary/90 hover:shadow-md transition-all active:scale-95 text-xs"
                            onClick={() => setView("create")}
                            disabled={view === "create" || view === "trash"}
                        >
                            <Plus className="mr-1 h-3.5 w-3.5" /> {t.dashboard.button_new}
                        </Button>
                    </div>
                </header>

                {/* Content View */}
                <div className="flex-1 overflow-auto p-4 scroll-smooth">
                    <AnimatePresence mode="wait">
                        {(view === "list" || view === "favorites" || view === "trash") && (
                            <motion.div
                                key="list"
                                initial={{ opacity: 0, scale: 0.98 }}
                                animate={{ opacity: 1, scale: 1 }}
                                exit={{ opacity: 0, scale: 0.98 }}
                                transition={{ duration: 0.2 }}
                                className="grid gap-4 grid-cols-1 md:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4"
                            >
                                {currentList.map((entry) => (
                                    <div
                                        key={entry.id}
                                        className={cn(
                                            "group relative bg-card hover:bg-accent/40 border border-border/40 hover:border-border/80 rounded-xl p-4 transition-all duration-200 cursor-pointer shadow-sm hover:shadow-md active:scale-[0.99]",
                                            entry.is_favorite && "border-yellow-500/20 bg-yellow-50/5"
                                        )}
                                        onClick={() => {
                                            setSelectedId(entry.id);
                                            setView("detail");
                                        }}
                                    >
                                        <div className="flex justify-between items-start mb-2">
                                            <div className="p-2 rounded-lg bg-blue-500/10 text-blue-500 group-hover:bg-blue-500 group-hover:text-white transition-colors">
                                                {(() => {
                                                    const cat = CATEGORIES.find(c => c.id === (entry.category || 'login'));
                                                    const Icon = cat ? cat.icon : CATEGORIES[0].icon;
                                                    return <Icon className="h-5 w-5" />;
                                                })()}
                                            </div>
                                            {entry.is_favorite && <Star className="h-4 w-4 text-yellow-400 fill-yellow-400" />}
                                        </div>
                                        <h3 className="font-semibold text-base leading-none mb-1">{entry.title}</h3>
                                        <p className="text-sm text-muted-foreground truncate">{entry.username || "—"}</p>
                                    </div>
                                ))}
                                {currentList.length === 0 && !loading && (
                                    <div className="col-span-full flex flex-col items-center justify-center py-20 text-muted-foreground opacity-50">
                                        <div className="h-16 w-16 bg-secondary rounded-full flex items-center justify-center mb-4">
                                            {view === "trash" ? <Trash2 className="h-8 w-8" /> : <ListIcon className="h-8 w-8" />}
                                        </div>
                                        <p>{view === "trash" ? t.dashboard.empty_trash : t.dashboard.no_items}</p>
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
                                className="max-w-xl mx-auto"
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
                                className="max-w-2xl mx-auto"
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
