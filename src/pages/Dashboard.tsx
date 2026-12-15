import { useEffect, useState, useRef, useMemo, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore, VaultEntry } from '../store';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import {
    Plus,
    Search,
    Settings as SettingsIcon,
    LogOut,
    User,
    Key,
    Copy,
    Smartphone,
    Star,
    Trash2,
    Inbox,
    ArrowDownAZ,
    Clock,
    AlertTriangle,
    Tag,
    CheckSquare,
    Terminal,
    Share2,
    X,
    Loader2,
    Folder,
    FolderPlus,
    Pencil,
} from 'lucide-react';
import { motion, AnimatePresence } from 'framer-motion';
import { cn } from '@/lib/utils';
import { translations } from '@/lib/i18n';
import { copyToClipboardSafely } from '@/lib/clipboard';
import { avatarFor } from '@/lib/avatar';
import { buildSafeCliCommand, formatOpsSubtitle, normalizeTags } from '@/lib/ops';
import Fuse from 'fuse.js';
import { toast } from 'sonner';
import * as OTPAuth from 'otpauth';
import { useVirtualizer } from '@tanstack/react-virtual';

import EntryDetail from '../components/EntryDetail';
import CreateEntry from '../components/CreateEntry';
import Settings from '../components/Settings';
import HandoverExport from '../components/HandoverExport';
import { UpdateTriggerButton } from '@/components/UpdateBanner';
import { CATEGORIES } from '@/components/CategorySelector';
import { entryProjectId, type Project } from '@/lib/projects';

type ViewState = 'list' | 'favorites' | 'trash' | 'create' | 'detail' | 'settings' | 'handover';

type BatchPanel = 'none' | 'add_tag' | 'remove_tag' | 'category' | 'project';

export default function Dashboard() {
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const language = useAppStore((state) => state.language);
    const clipboardClearDuration = useAppStore((state) => state.clipboardClearDuration);
    const sortMode = useAppStore((state) => state.sortMode);
    const setSortMode = useAppStore((state) => state.setSortMode);

    const [loading, setLoading] = useState(false);
    const [view, setView] = useState<ViewState>('list');
    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [searchQuery, setSearchQuery] = useState('');
    const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
    const [selectedCategory, setSelectedCategory] = useState<string | null>(null);
    const [selectedTag, setSelectedTag] = useState<string | null>(null);
    const [projects, setProjects] = useState<Project[]>([]);
    const [projectForm, setProjectForm] = useState<{ id: string | null; name: string } | null>(
        null
    );
    const [projectBusy, setProjectBusy] = useState(false);
    const [allEntries, setAllEntries] = useState<VaultEntry[]>([]);
    const [allTrash, setAllTrash] = useState<VaultEntry[]>([]);
    const [highlightedIndex, setHighlightedIndex] = useState(0);
    const [refreshTick, setRefreshTick] = useState(0);
    const [loadError, setLoadError] = useState<string | null>(null);

    const [selectMode, setSelectMode] = useState(false);
    const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
    const [handoverInitialIds, setHandoverInitialIds] = useState<string[]>([]);
    const [batchPanel, setBatchPanel] = useState<BatchPanel>('none');
    const [batchTagInput, setBatchTagInput] = useState('');
    const [batchCategory, setBatchCategory] = useState('login');
    const [batchProject, setBatchProject] = useState('');
    const [batchBusy, setBatchBusy] = useState(false);
    const [dragState, setDragState] = useState<{
        ids: string[];
        label: string;
        x: number;
        y: number;
        overProjectId: string | null;
    } | null>(null);

    const searchInputRef = useRef<HTMLInputElement>(null);
    const rowRefs = useRef<Map<number, HTMLDivElement>>(new Map());
    const scrollParentRef = useRef<HTMLDivElement>(null);
    const dragSessionRef = useRef<{
        ids: string[];
        label: string;
        startX: number;
        startY: number;
        active: boolean;
    } | null>(null);
    const dragStateRef = useRef<{
        ids: string[];
        label: string;
        x: number;
        y: number;
        overProjectId: string | null;
    } | null>(null);
    const suppressClickRef = useRef(false);

    const t = translations[language];

    const isListView = view === 'list' || view === 'favorites' || view === 'trash';

    const fetchProjects = useCallback(async () => {
        try {
            const data = await invoke<Project[]>('get_projects');
            setProjects(data);
            setSelectedProjectId((prev) =>
                prev && !data.some((project) => project.id === prev) ? null : prev
            );
        } catch (e) {
            console.error(e);
        }
    }, []);

    const fetchData = useCallback(async () => {
        setLoading(true);
        try {
            await fetchProjects();
            if (view === 'trash') {
                const data = await invoke<VaultEntry[]>('get_trash_entries');
                setAllTrash(data);
            } else if (view === 'list' || view === 'favorites' || view === 'handover') {
                const data = await invoke<VaultEntry[]>('get_entries');
                setAllEntries(data);
            }
            setLoadError(null);
        } catch (e) {
            console.error(e);
            setLoadError(String(e));
            toast.error(translations[useAppStore.getState().language].dashboard.load_failed);
        } finally {
            setLoading(false);
        }
    }, [view, fetchProjects]);

    const copyToClipboard = useCallback(
        async (text: string, label: string) => {
            try {
                await copyToClipboardSafely(text, clipboardClearDuration);
                toast.success(t.dashboard.toast_copied.replace('{label}', label), {
                    duration: 1500,
                });
            } catch (err) {
                console.error('Failed to copy', err);
                toast.error(t.dashboard.toast_copy_failed.replace('{label}', label));
            }
        },
        [clipboardClearDuration, t]
    );

    const copyPasswordById = useCallback(
        async (id: string) => {
            try {
                const detail: any = await invoke('get_entry', { id });
                if (detail?.password_decrypted)
                    await copyToClipboard(detail.password_decrypted, t.dashboard.label_password);
            } catch (err) {
                console.error(err);
                toast.error(t.dashboard.toast_fetch_password_failed);
            }
        },
        [copyToClipboard, t]
    );

    const copyTOTPById = useCallback(
        async (id: string) => {
            try {
                const detail: any = await invoke('get_entry', { id });
                if (detail?.totp_secret_decrypted) {
                    const totp = new OTPAuth.TOTP({
                        secret: OTPAuth.Secret.fromBase32(detail.totp_secret_decrypted),
                        algorithm: 'SHA1',
                        digits: 6,
                        period: 30,
                    });
                    await copyToClipboard(totp.generate(), t.dashboard.label_totp);
                } else {
                    toast.info(t.dashboard.toast_no_totp);
                }
            } catch (err) {
                console.error(err);
                toast.error(t.dashboard.toast_totp_failed);
            }
        },
        [copyToClipboard, t]
    );

    useEffect(() => {
        if (isListView || view === 'handover') fetchData();
    }, [view, refreshTick, fetchData, isListView]);

    // Multi-select is only meaningful on the active list and favorites views.
    useEffect(() => {
        if (view !== 'list' && view !== 'favorites') {
            setSelectMode(false);
            setSelectedIds(new Set());
            setBatchPanel('none');
            setBatchTagInput('');
        }
    }, [view]);

    const baseList = useMemo(() => {
        if (view === 'trash') return allTrash;
        if (view === 'favorites') {
            return allEntries.filter(
                (e) =>
                    e.is_favorite &&
                    (!selectedProjectId || entryProjectId(e) === selectedProjectId)
            );
        }
        return allEntries.filter((e) => {
            if (selectedProjectId && entryProjectId(e) !== selectedProjectId) return false;
            if (selectedCategory && (e.category || 'login') !== selectedCategory) return false;
            if (selectedTag && !(e.tags ?? []).includes(selectedTag)) return false;
            return true;
        });
    }, [view, allEntries, allTrash, selectedProjectId, selectedCategory, selectedTag]);

    // Build Fuse index only when the underlying list changes, not on every keystroke.
    const fuse = useMemo(
        () =>
            new Fuse(baseList, {
                keys: ['title', 'username', 'url', 'host', 'db_name', 'tags'],
                threshold: 0.4,
            }),
        [baseList]
    );

    const currentList = useMemo(() => {
        if (searchQuery) {
            return fuse.search(searchQuery).map((r) => r.item);
        }
        if (sortMode === 'alpha') {
            return [...baseList].sort((a, b) =>
                a.title.localeCompare(b.title, undefined, { sensitivity: 'base' })
            );
        }
        // 'recent' mode: keep backend order (updated_at DESC)
        return baseList;
    }, [baseList, fuse, searchQuery, sortMode]);

    const groupedList = useMemo(() => {
        if (searchQuery || sortMode !== 'alpha') return null;
        const groups: { letter: string; startIndex: number; items: VaultEntry[] }[] = [];
        let lastLetter = '';
        currentList.forEach((entry, idx) => {
            const ch = (entry.title || '').trim()[0] || '#';
            let letter: string;
            if (/[A-Za-z]/.test(ch)) letter = ch.toUpperCase();
            else if (/[一-鿿]/.test(ch)) letter = ch;
            else letter = '#';
            if (letter !== lastLetter) {
                groups.push({ letter, startIndex: idx, items: [] });
                lastLetter = letter;
            }
            groups[groups.length - 1].items.push(entry);
        });
        return groups.length > 1 ? groups : null;
    }, [currentList, searchQuery, sortMode]);

    // Flatten headers + rows into a single virtualizable list. `rowIdx` for
    // `row` items equals their position in `currentList` so keyboard nav and
    // highlightedIndex semantics stay unchanged.
    type FlatItem =
        { kind: 'header'; letter: string } | { kind: 'row'; entry: VaultEntry; rowIdx: number };
    const flatItems = useMemo<FlatItem[]>(() => {
        if (groupedList) {
            const out: FlatItem[] = [];
            for (const g of groupedList) {
                out.push({ kind: 'header', letter: g.letter });
                g.items.forEach((entry, i) => {
                    out.push({ kind: 'row', entry, rowIdx: g.startIndex + i });
                });
            }
            return out;
        }
        return currentList.map((entry, idx) => ({ kind: 'row' as const, entry, rowIdx: idx }));
    }, [groupedList, currentList]);

    // Map row index back to virtual index for highlight-scroll.
    const rowIdxToVirtual = useMemo(() => {
        const m = new Map<number, number>();
        flatItems.forEach((it, vi) => {
            if (it.kind === 'row') m.set(it.rowIdx, vi);
        });
        return m;
    }, [flatItems]);

    const rowVirtualizer = useVirtualizer({
        count: isListView ? flatItems.length : 0,
        getScrollElement: () => scrollParentRef.current,
        estimateSize: (i) => (flatItems[i]?.kind === 'header' ? 28 : 48),
        overscan: 8,
    });

    useEffect(() => {
        setHighlightedIndex(0);
    }, [view, selectedProjectId, selectedCategory, selectedTag, searchQuery]);

    useEffect(() => {
        if (highlightedIndex >= currentList.length) {
            setHighlightedIndex(Math.max(0, currentList.length - 1));
        }
    }, [currentList, highlightedIndex]);

    // Scroll the highlighted row into view exactly once per index change.
    // Doing this via a render-time ref callback re-fires on every render and
    // causes layout thrash on hover.
    useEffect(() => {
        const vIdx = rowIdxToVirtual.get(highlightedIndex);
        if (vIdx !== undefined) {
            rowVirtualizer.scrollToIndex(vIdx, { align: 'auto' });
        }
    }, [highlightedIndex, rowIdxToVirtual, rowVirtualizer]);

    const toggleSelectId = useCallback((id: string) => {
        setSelectedIds((prev) => {
            const next = new Set(prev);
            if (next.has(id)) next.delete(id);
            else next.add(id);
            return next;
        });
    }, []);

    const exitSelectMode = useCallback(() => {
        setSelectMode(false);
        setSelectedIds(new Set());
        setBatchPanel('none');
        setBatchTagInput('');
    }, []);

    const toggleSelectMode = useCallback(() => {
        if (selectMode) {
            exitSelectMode();
        } else {
            setSelectMode(true);
        }
    }, [selectMode, exitSelectMode]);

    const openHandover = useCallback((initialIds: string[] = []) => {
        setHandoverInitialIds(initialIds);
        setSelectMode(false);
        setSelectedIds(new Set());
        setBatchPanel('none');
        setBatchTagInput('');
        setSelectedId(null);
        setView('handover');
    }, []);

    useEffect(() => {
        const handleKeyDown = (e: KeyboardEvent) => {
            const cmdOrCtrl = e.metaKey || e.ctrlKey;
            const key = e.key.toLowerCase();

            // Shortcuts must not hijack normal typing. Inside an editable field
            // only the search shortcut and Escape are honoured.
            const eventTarget = e.target as HTMLElement | null;
            const isEditable =
                !!eventTarget &&
                (eventTarget.tagName === 'INPUT' ||
                    eventTarget.tagName === 'TEXTAREA' ||
                    eventTarget.tagName === 'SELECT' ||
                    eventTarget.isContentEditable);

            if (cmdOrCtrl && (key === 'k' || key === 'f')) {
                e.preventDefault();
                e.stopPropagation();
                if (!isListView) {
                    setView('list');
                    setSelectedId(null);
                }
                requestAnimationFrame(() => {
                    searchInputRef.current?.focus();
                    searchInputRef.current?.select();
                });
                return;
            }
            if (isEditable && e.key !== 'Escape') return;

            if (cmdOrCtrl && key === 'n') {
                e.preventDefault();
                if (view !== 'trash') setView('create');
                return;
            }

            if (cmdOrCtrl && (key === 'c' || key === 'b' || key === '\\')) {
                if (!isListView) return;
                const target = currentList[highlightedIndex];
                if (!target) return;
                const sel = window.getSelection();
                if (sel && sel.toString().length > 0) return;
                e.preventDefault();
                if (key === 'c') copyPasswordById(target.id);
                else if (key === 'b') {
                    if (target.username)
                        copyToClipboard(target.username, t.dashboard.label_username);
                    else toast.info(t.dashboard.toast_no_username);
                } else copyTOTPById(target.id);
                return;
            }
            if (e.key === 'Escape') {
                if (selectMode) {
                    exitSelectMode();
                } else if (view === 'handover') {
                    setHandoverInitialIds([]);
                    setView('list');
                } else if (selectedId) {
                    setSelectedId(null);
                    setView('list');
                } else if (view === 'create' || view === 'settings' || view === 'favorites') {
                    setView('list');
                } else if (searchQuery) {
                    setSearchQuery('');
                } else if (selectedTag) {
                    setSelectedTag(null);
                }
                return;
            }

            if (isListView && !selectedId && !cmdOrCtrl) {
                if (e.key === 'ArrowDown') {
                    e.preventDefault();
                    setHighlightedIndex((i) => Math.min(currentList.length - 1, i + 1));
                    return;
                }
                if (e.key === 'ArrowUp') {
                    e.preventDefault();
                    setHighlightedIndex((i) => Math.max(0, i - 1));
                    return;
                }
                if (e.key === 'Enter') {
                    const target = currentList[highlightedIndex];
                    if (target) {
                        e.preventDefault();
                        if (selectMode) {
                            toggleSelectId(target.id);
                        } else {
                            setSelectedId(target.id);
                            setView('detail');
                        }
                    }
                    return;
                }
            }
        };
        window.addEventListener('keydown', handleKeyDown);
        return () => window.removeEventListener('keydown', handleKeyDown);
    }, [
        view,
        selectedId,
        searchQuery,
        selectedTag,
        isListView,
        currentList,
        highlightedIndex,
        copyPasswordById,
        copyTOTPById,
        copyToClipboard,
        selectMode,
        toggleSelectId,
        exitSelectMode,
        t,
    ]);

    const scopedEntries = useMemo(
        () =>
            selectedProjectId
                ? allEntries.filter((e) => entryProjectId(e) === selectedProjectId)
                : allEntries,
        [allEntries, selectedProjectId]
    );

    const counts = useMemo(() => {
        const byCategory: Record<string, number> = {};
        let favs = 0;
        for (const e of scopedEntries) {
            const c = e.category || 'login';
            byCategory[c] = (byCategory[c] || 0) + 1;
            if (e.is_favorite) favs++;
        }
        return { total: allEntries.length, favs, byCategory };
    }, [allEntries, scopedEntries]);

    const projectCounts = useMemo(() => {
        const map: Record<string, number> = {};
        for (const e of allEntries) {
            const pid = entryProjectId(e);
            map[pid] = (map[pid] || 0) + 1;
        }
        return map;
    }, [allEntries]);

    const tagCounts = useMemo(() => {
        const map = new Map<string, number>();
        for (const entry of allEntries) {
            for (const tag of normalizeTags(entry.tags ?? [])) {
                map.set(tag, (map.get(tag) ?? 0) + 1);
            }
        }
        return Array.from(map.entries())
            .map(([tag, count]) => ({ tag, count }))
            .sort(
                (a, b) =>
                    b.count - a.count ||
                    a.tag.localeCompare(b.tag, undefined, { sensitivity: 'base' })
            );
    }, [allEntries]);

    const allTags = useMemo(() => tagCounts.map((item) => item.tag), [tagCounts]);

    const selectedEntryTags = useMemo(() => {
        const set = new Set<string>();
        for (const entry of allEntries) {
            if (!selectedIds.has(entry.id)) continue;
            for (const tag of normalizeTags(entry.tags ?? [])) set.add(tag);
        }
        return Array.from(set).sort((a, b) =>
            a.localeCompare(b, undefined, { sensitivity: 'base' })
        );
    }, [allEntries, selectedIds]);

    const triggerRefresh = useCallback(() => setRefreshTick((t) => t + 1), []);

    const saveProject = async () => {
        if (!projectForm || projectBusy) return;
        const name = projectForm.name.trim();
        if (!name) return;
        setProjectBusy(true);
        try {
            if (projectForm.id) {
                await invoke('update_project', { id: projectForm.id, payload: { name } });
                toast.success(t.dashboard.project_updated);
            } else {
                const created = await invoke<Project>('create_project', { payload: { name } });
                toast.success(t.dashboard.project_created);
                setSelectedProjectId(created.id);
                setSelectedCategory(null);
                setView('list');
            }
            setProjectForm(null);
            triggerRefresh();
        } catch (e) {
            console.error(e);
            toast.error(t.dashboard.project_failed);
        } finally {
            setProjectBusy(false);
        }
    };

    const handleDeleteProject = async (project: Project) => {
        if (projectBusy) return;
        if (!confirm(t.sidebar.delete_project_confirm)) return;
        setProjectBusy(true);
        try {
            await invoke('delete_project', { id: project.id });
            toast.success(t.dashboard.project_deleted);
            if (selectedProjectId === project.id) {
                setSelectedProjectId(null);
                setSelectedCategory(null);
            }
            setProjectForm(null);
            triggerRefresh();
        } catch (e) {
            console.error(e);
            toast.error(t.dashboard.project_failed);
        } finally {
            setProjectBusy(false);
        }
    };

    const handleLogout = async () => {
        try {
            await invoke('logout');
        } catch (e) {
            console.error('Logout failed', e);
        }
        setAuthenticated(false);
    };

    const handleCopyUsername = (e: React.MouseEvent, username: string) => {
        e.stopPropagation();
        copyToClipboard(username, t.dashboard.label_username);
    };
    const handleCopyURL = (e: React.MouseEvent, url: string) => {
        e.stopPropagation();
        copyToClipboard(url, t.dashboard.label_url);
    };
    const handleCopyPassword = (e: React.MouseEvent, id: string) => {
        e.stopPropagation();
        copyPasswordById(id);
    };
    const handleCopyTOTP = (e: React.MouseEvent, id: string) => {
        e.stopPropagation();
        copyTOTPById(id);
    };
    const handleCopyCli = (e: React.MouseEvent, command: string) => {
        e.stopPropagation();
        copyToClipboard(command, t.dashboard.label_cli);
    };

    const openBatchPanel = (panel: Exclude<BatchPanel, 'none'>) => {
        if (batchPanel === panel) {
            setBatchPanel('none');
            return;
        }
        setBatchPanel(panel);
        if (panel === 'add_tag') {
            setBatchTagInput('');
        } else if (panel === 'remove_tag') {
            setBatchTagInput(selectedEntryTags[0] ?? '');
        } else if (panel === 'category') {
            const first = allEntries.find((entry) => selectedIds.has(entry.id));
            setBatchCategory(first?.category || 'login');
        } else if (panel === 'project') {
            const first = allEntries.find((entry) => selectedIds.has(entry.id));
            setBatchProject(
                first ? entryProjectId(first) : selectedProjectId || projects[0]?.id || 'default'
            );
        }
    };

    const batchValue =
        batchPanel === 'add_tag'
            ? batchTagInput.trim()
            : batchPanel === 'remove_tag'
              ? batchTagInput
              : batchPanel === 'category'
                ? batchCategory
                : batchPanel === 'project'
                  ? batchProject
                  : '';

    const handleBatchApply = async () => {
        if (selectedIds.size === 0 || batchBusy || batchPanel === 'none' || !batchValue) return;
        const ids = Array.from(selectedIds);
        let addTags: string[] = [];
        let removeTags: string[] = [];
        let category: string | null = null;
        let projectId: string | null = null;
        if (batchPanel === 'add_tag') {
            addTags = [batchTagInput.trim()];
        } else if (batchPanel === 'remove_tag') {
            removeTags = [batchTagInput];
        } else if (batchPanel === 'category') {
            category = batchCategory;
        } else {
            projectId = batchProject;
        }
        setBatchBusy(true);
        try {
            const updated = await invoke<number>('batch_update_entries', {
                payload: { ids, addTags, removeTags, category, projectId },
            });
            toast.success(t.dashboard.batch_updated.replace('{count}', String(updated)));
            setBatchPanel('none');
            setBatchTagInput('');
            triggerRefresh();
        } catch (e) {
            console.error(e);
            toast.error(t.dashboard.batch_failed);
        } finally {
            setBatchBusy(false);
        }
    };

    const moveEntriesToProject = useCallback(
        async (ids: string[], projectId: string) => {
            const targets = ids.filter((id) => {
                const entry = allEntries.find((item) => item.id === id);
                return entry && entryProjectId(entry) !== projectId;
            });
            if (targets.length === 0) return;
            try {
                const updated = await invoke<number>('batch_update_entries', {
                    payload: {
                        ids: targets,
                        addTags: [],
                        removeTags: [],
                        category: null,
                        projectId,
                    },
                });
                if (updated > 0) {
                    const project = projects.find((item) => item.id === projectId);
                    const name = project?.name.trim() || t.sidebar.default_project;
                    toast.success(
                        t.dashboard.moved_to_project.replace('{project}', name)
                    );
                    setSelectedIds((prev) => {
                        const next = new Set(prev);
                        for (const id of targets) next.delete(id);
                        return next;
                    });
                    triggerRefresh();
                }
            } catch (e) {
                console.error(e);
                toast.error(t.dashboard.project_failed);
            }
        },
        [allEntries, projects, t, triggerRefresh]
    );

    useEffect(() => {
        const setDrag = (
            next: {
                ids: string[];
                label: string;
                x: number;
                y: number;
                overProjectId: string | null;
            } | null
        ) => {
            dragStateRef.current = next;
            setDragState(next);
        };
        const resetBody = () => {
            document.body.style.userSelect = '';
            document.body.style.cursor = '';
        };
        const onPointerMove = (e: PointerEvent) => {
            const session = dragSessionRef.current;
            if (!session) return;
            if (!session.active) {
                if (Math.hypot(e.clientX - session.startX, e.clientY - session.startY) < 6) {
                    return;
                }
                session.active = true;
                suppressClickRef.current = true;
                document.body.style.userSelect = 'none';
                document.body.style.cursor = 'grabbing';
            }
            const el = document.elementFromPoint(e.clientX, e.clientY);
            const dropEl = el?.closest('[data-project-drop-id]') as HTMLElement | null;
            setDrag({
                ids: session.ids,
                label: session.label,
                x: e.clientX,
                y: e.clientY,
                overProjectId: dropEl?.dataset.projectDropId || null,
            });
        };
        const onPointerUp = (e: PointerEvent) => {
            const session = dragSessionRef.current;
            dragSessionRef.current = null;
            const current = dragStateRef.current;
            setDrag(null);
            if (!session || !session.active) {
                resetBody();
                return;
            }
            resetBody();
            window.setTimeout(() => {
                suppressClickRef.current = false;
            }, 0);
            const el = document.elementFromPoint(e.clientX, e.clientY);
            const dropEl = el?.closest('[data-project-drop-id]') as HTMLElement | null;
            const projectId = dropEl?.dataset.projectDropId || current?.overProjectId;
            if (projectId) void moveEntriesToProject(session.ids, projectId);
        };
        const onPointerCancel = () => {
            dragSessionRef.current = null;
            setDrag(null);
            resetBody();
            window.setTimeout(() => {
                suppressClickRef.current = false;
            }, 0);
        };
        window.addEventListener('pointermove', onPointerMove);
        window.addEventListener('pointerup', onPointerUp);
        window.addEventListener('pointercancel', onPointerCancel);
        window.addEventListener('blur', onPointerCancel);
        return () => {
            window.removeEventListener('pointermove', onPointerMove);
            window.removeEventListener('pointerup', onPointerUp);
            window.removeEventListener('pointercancel', onPointerCancel);
            window.removeEventListener('blur', onPointerCancel);
            resetBody();
        };
    }, [moveEntriesToProject]);

    const handleEntryPointerDown = (e: React.PointerEvent<HTMLDivElement>, entry: VaultEntry) => {
        if (view === 'trash' || e.button !== 0) return;
        const target = e.target as HTMLElement;
        if (target.closest('button, input, a, textarea, select')) return;
        const ids =
            selectMode && selectedIds.has(entry.id) ? Array.from(selectedIds) : [entry.id];
        const label =
            ids.length === 1
                ? entry.title
                : t.dashboard.selected_count.replace('{count}', String(ids.length));
        dragSessionRef.current = {
            ids,
            label,
            startX: e.clientX,
            startY: e.clientY,
            active: false,
        };
    };

    const isMac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.userAgent);

    const navBtn = (active: boolean, danger = false) =>
        cn(
            'w-full flex items-center justify-between h-7 rounded-md px-2 text-[13px] gap-2 transition-colors',
            active
                ? danger
                    ? 'bg-destructive/12 text-destructive font-medium'
                    : 'bg-brand-soft text-brand font-medium'
                : 'text-muted-foreground hover:text-foreground hover:bg-accent/70'
        );

    const NavItem = ({
        icon: Icon,
        label,
        count,
        active,
        danger,
        onClick,
    }: {
        icon: any;
        label: string;
        count?: number;
        active: boolean;
        danger?: boolean;
        onClick: () => void;
    }) => (
        <button className={navBtn(active, danger)} onClick={onClick}>
            <span className="flex items-center gap-2 min-w-0">
                <Icon className="h-3.5 w-3.5 shrink-0" />
                <span className="truncate">{label}</span>
            </span>
            {count !== undefined && count > 0 && (
                <span
                    className={cn(
                        'text-[11px] font-mono tabular-nums shrink-0',
                        active ? '' : 'text-muted-foreground/70'
                    )}
                >
                    {count}
                </span>
            )}
        </button>
    );

    const projectLabel = (project: Project) =>
        project.name.trim() || t.sidebar.default_project;
    const currentProject = selectedProjectId
        ? projects.find((project) => project.id === selectedProjectId)
        : undefined;
    const headerTitle = (() => {
        if (view === 'favorites') return t.dashboard.header_favorites;
        if (view === 'trash') return t.dashboard.header_trash;
        if (view === 'create') return t.dashboard.header_new;
        if (view === 'detail') return t.dashboard.header_detail;
        if (view === 'settings') return t.dashboard.header_settings;
        if (view === 'handover') return t.sidebar.handover_export;
        const parts: string[] = [];
        if (currentProject) parts.push(projectLabel(currentProject));
        if (selectedCategory) {
            const cat = CATEGORIES.find((c) => c.id === selectedCategory);
            if (cat) parts.push(t.create[cat.labelKey]);
        }
        return parts.length > 0 ? parts.join(' / ') : t.dashboard.header_all;
    })();

    const dragTargetProject = dragState?.overProjectId
        ? projects.find((project) => project.id === dragState.overProjectId)
        : undefined;

    const showBatchToolbar = selectMode && (view === 'list' || view === 'favorites');

    return (
        <div className="flex h-screen bg-background overflow-hidden font-sans text-foreground">
            <aside className="w-[220px] flex-shrink-0 bg-sidebar border-r border-border flex flex-col select-none">
                <div data-tauri-drag-region className="h-12 shrink-0" />

                <div className="flex-1 px-2.5 overflow-y-auto pb-2">
                    <div className="space-y-px">
                        <NavItem
                            icon={Inbox}
                            label={t.sidebar.all_items}
                            count={counts.total}
                            active={
                                view === 'list' &&
                                !selectedProjectId &&
                                !selectedCategory &&
                                !selectedTag
                            }
                            onClick={() => {
                                setView('list');
                                setSelectedProjectId(null);
                                setSelectedCategory(null);
                                setSelectedTag(null);
                                setSelectedId(null);
                            }}
                        />
                        <NavItem
                            icon={Star}
                            label={t.sidebar.favorites}
                            count={counts.favs}
                            active={view === 'favorites'}
                            onClick={() => {
                                setView('favorites');
                                setSelectedCategory(null);
                                setSelectedTag(null);
                                setSelectedId(null);
                            }}
                        />
                        <NavItem
                            icon={Trash2}
                            label={t.sidebar.trash}
                            active={view === 'trash'}
                            danger
                            onClick={() => {
                                setView('trash');
                                setSelectedCategory(null);
                                setSelectedTag(null);
                                setSelectedId(null);
                            }}
                        />
                    </div>

                    <div className="mt-5">
                        <div className="flex items-center justify-between px-2 mb-1">
                            <div className="text-[10.5px] font-medium uppercase tracking-wider text-muted-foreground/60">
                                {t.sidebar.projects}
                            </div>
                            <button
                                type="button"
                                className="h-5 w-5 inline-flex items-center justify-center rounded text-muted-foreground/70 hover:text-foreground hover:bg-accent"
                                title={t.sidebar.new_project}
                                onClick={() => setProjectForm({ id: null, name: '' })}
                            >
                                <FolderPlus className="h-3 w-3" />
                            </button>
                        </div>
                        {projectForm && (
                            <div className="px-2 mb-1.5 space-y-1.5">
                                <Input
                                    autoFocus
                                    value={projectForm.name}
                                    onChange={(e) =>
                                        setProjectForm({ ...projectForm, name: e.target.value })
                                    }
                                    onKeyDown={(e) => {
                                        if (e.key === 'Enter') void saveProject();
                                        if (e.key === 'Escape') setProjectForm(null);
                                    }}
                                    placeholder={t.sidebar.project_name_placeholder}
                                    className="h-7 text-[12px]"
                                />
                                <div className="flex gap-1">
                                    <Button
                                        type="button"
                                        size="sm"
                                        className="h-6 px-2 text-[11px]"
                                        disabled={projectBusy || !projectForm.name.trim()}
                                        onClick={() => void saveProject()}
                                    >
                                        {t.common.save}
                                    </Button>
                                    <Button
                                        type="button"
                                        size="sm"
                                        variant="outline"
                                        className="h-6 px-2 text-[11px]"
                                        onClick={() => setProjectForm(null)}
                                    >
                                        {t.common.cancel}
                                    </Button>
                                </div>
                            </div>
                        )}
                        <div className="space-y-px">
                            <NavItem
                                icon={Folder}
                                label={t.sidebar.all_projects}
                                count={counts.total}
                                active={
                                    view === 'list' &&
                                    !selectedProjectId &&
                                    !selectedCategory &&
                                    !selectedTag
                                }
                                onClick={() => {
                                    setView('list');
                                    setSelectedProjectId(null);
                                    setSelectedCategory(null);
                                    setSelectedTag(null);
                                    setSelectedId(null);
                                }}
                            />
                            {projects.map((project) => {
                                const active = selectedProjectId === project.id && view === 'list';
                                return (
                                    <div
                                        key={project.id}
                                        data-project-drop-id={project.id}
                                        className={cn(
                                            'group/project relative rounded-md transition-shadow',
                                            dragState?.overProjectId === project.id &&
                                                'ring-2 ring-brand ring-offset-1 ring-offset-sidebar bg-brand-soft/50'
                                        )}
                                    >
                                        <NavItem
                                            icon={Folder}
                                            label={projectLabel(project)}
                                            count={projectCounts[project.id] || 0}
                                            active={active}
                                            onClick={() => {
                                                setSelectedProjectId(project.id);
                                                setSelectedCategory(null);
                                                setView('list');
                                                setSelectedId(null);
                                            }}
                                        />
                                        <div className="absolute right-1 top-1/2 -translate-y-1/2 hidden group-hover/project:flex items-center gap-0.5 bg-sidebar pl-1">
                                            <button
                                                type="button"
                                                className="h-5 w-5 inline-flex items-center justify-center rounded text-muted-foreground hover:text-foreground hover:bg-accent"
                                                title={t.sidebar.rename_project}
                                                onClick={(e) => {
                                                    e.stopPropagation();
                                                    setProjectForm({
                                                        id: project.id,
                                                        name: project.name,
                                                    });
                                                }}
                                            >
                                                <Pencil className="h-3 w-3" />
                                            </button>
                                            <button
                                                type="button"
                                                className="h-5 w-5 inline-flex items-center justify-center rounded text-muted-foreground hover:text-destructive hover:bg-destructive/10"
                                                title={t.sidebar.delete_project}
                                                onClick={(e) => {
                                                    e.stopPropagation();
                                                    void handleDeleteProject(project);
                                                }}
                                            >
                                                <Trash2 className="h-3 w-3" />
                                            </button>
                                        </div>
                                    </div>
                                );
                            })}
                        </div>
                    </div>

                    <div className="mt-5">
                        <div className="px-2 mb-1 text-[10.5px] font-medium uppercase tracking-wider text-muted-foreground/60">
                            {t.sidebar.categories}
                        </div>
                        {selectedProjectId ? (
                            <div className="space-y-px">
                                {CATEGORIES.map((cat) => {
                                    const Icon = cat.icon;
                                    const label = t.create[cat.labelKey];
                                    const active = selectedCategory === cat.id && view === 'list';
                                    return (
                                        <NavItem
                                            key={cat.id}
                                            icon={Icon}
                                            label={label}
                                            count={counts.byCategory[cat.id]}
                                            active={active}
                                            onClick={() => {
                                                setSelectedCategory(cat.id);
                                                setView('list');
                                                setSelectedId(null);
                                            }}
                                        />
                                    );
                                })}
                            </div>
                        ) : (
                            <div className="px-2 py-1 text-[11.5px] text-muted-foreground/60">
                                {t.sidebar.no_project_selected}
                            </div>
                        )}
                    </div>

                    <div className="mt-5">
                        <div className="px-2 mb-1 text-[10.5px] font-medium uppercase tracking-wider text-muted-foreground/60">
                            {t.sidebar.tags}
                        </div>
                        {tagCounts.length === 0 ? (
                            <div className="px-2 py-1 text-[11.5px] text-muted-foreground/60">
                                {t.sidebar.no_tags}
                            </div>
                        ) : (
                            <div className="space-y-px">
                                {tagCounts.map(({ tag, count }) => (
                                    <NavItem
                                        key={tag}
                                        icon={Tag}
                                        label={tag}
                                        count={count}
                                        active={view === 'list' && selectedTag === tag}
                                        onClick={() => {
                                            setSelectedTag((prev) => (prev === tag ? null : tag));
                                            setView('list');
                                            setSelectedId(null);
                                        }}
                                    />
                                ))}
                            </div>
                        )}
                    </div>
                </div>

                <div className="px-2.5 py-2 border-t border-border space-y-px">
                    <UpdateTriggerButton variant="sidebar" className="mb-1" />
                    <NavItem
                        icon={Share2}
                        label={t.sidebar.handover_export}
                        active={view === 'handover'}
                        onClick={() => openHandover([])}
                    />
                    <NavItem
                        icon={SettingsIcon}
                        label={t.sidebar.settings}
                        active={view === 'settings'}
                        onClick={() => {
                            setView('settings');
                            setSelectedId(null);
                        }}
                    />
                    <button
                        className={cn(
                            navBtn(false),
                            'hover:text-destructive hover:bg-destructive/10'
                        )}
                        onClick={handleLogout}
                    >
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
                            {headerTitle}
                        </h1>
                    </div>

                    <div className="flex items-center gap-2 relative z-10">
                        {(view === 'list' || view === 'favorites') && currentList.length > 0 && (
                            <button
                                type="button"
                                onClick={toggleSelectMode}
                                className={cn(
                                    'h-8 px-2.5 inline-flex items-center gap-1.5 rounded-md text-[12px] transition-colors',
                                    selectMode
                                        ? 'bg-brand-soft text-brand font-medium'
                                        : 'text-muted-foreground hover:text-foreground hover:bg-accent'
                                )}
                                title={
                                    selectMode ? t.dashboard.cancel_select : t.dashboard.select_mode
                                }
                            >
                                <CheckSquare className="h-3.5 w-3.5" />
                                {selectMode ? t.dashboard.cancel_select : t.dashboard.select_mode}
                            </button>
                        )}
                        {(view === 'list' || view === 'favorites') && (
                            <button
                                type="button"
                                onClick={() =>
                                    setSortMode(sortMode === 'alpha' ? 'recent' : 'alpha')
                                }
                                className="h-8 w-8 inline-flex items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-accent transition-colors"
                                title={
                                    sortMode === 'alpha'
                                        ? t.dashboard.sort_alpha
                                        : t.dashboard.sort_recent
                                }
                            >
                                {sortMode === 'alpha' ? (
                                    <ArrowDownAZ className="h-3.5 w-3.5" />
                                ) : (
                                    <Clock className="h-3.5 w-3.5" />
                                )}
                            </button>
                        )}
                        {(view === 'list' || view === 'favorites' || view === 'trash') && (
                            <div className="relative">
                                <Search className="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground/60" />
                                <Input
                                    ref={searchInputRef}
                                    placeholder={t.dashboard.search_placeholder}
                                    className="w-56 pl-8 pr-12 h-8 text-[13px] bg-muted/60 border-transparent focus-visible:bg-background focus-visible:border-border"
                                    value={searchQuery}
                                    onChange={(e) => setSearchQuery(e.target.value)}
                                />
                                <kbd className="absolute right-2 top-1/2 -translate-y-1/2 text-[10px] text-muted-foreground/70 pointer-events-none font-mono tracking-tight">
                                    {isMac ? '⌘K' : 'Ctrl K'}
                                </kbd>
                            </div>
                        )}
                        <Button
                            size="sm"
                            className="h-8 px-3 text-[12.5px]"
                            onClick={() => setView('create')}
                            disabled={view === 'create' || view === 'trash' || view === 'handover'}
                            title="⌘N"
                        >
                            <Plus className="mr-1 h-3.5 w-3.5" /> {t.dashboard.button_new}
                        </Button>
                    </div>
                </header>

                {view === 'list' && selectedTag && (
                    <div className="flex items-center gap-2 px-5 py-1.5 border-b border-border/60 bg-muted/30 shrink-0">
                        <span className="inline-flex items-center gap-1 rounded bg-brand-soft px-2 py-0.5 text-[11.5px] font-medium text-brand">
                            <Tag className="h-3 w-3 shrink-0" />
                            {t.dashboard.filter_tag_prefix.replace('{tag}', selectedTag)}
                            <button
                                type="button"
                                onClick={() => setSelectedTag(null)}
                                className="ml-0.5 rounded p-0.5 text-brand/70 transition-colors hover:bg-brand/10 hover:text-brand"
                                title={t.dashboard.clear_filters}
                                aria-label={t.dashboard.clear_filters}
                            >
                                <X className="h-3 w-3" />
                            </button>
                        </span>
                    </div>
                )}

                {loadError && (
                    <div className="flex items-center justify-between gap-3 px-5 py-2 border-b border-destructive/25 bg-destructive/8 shrink-0">
                        <div className="flex items-center gap-2 min-w-0">
                            <AlertTriangle className="h-3.5 w-3.5 text-destructive shrink-0" />
                            <span className="text-[12px] text-destructive truncate">
                                {t.dashboard.load_failed}
                            </span>
                            <span className="text-[11px] text-muted-foreground font-mono truncate hidden sm:inline">
                                {loadError}
                            </span>
                        </div>
                        <button
                            type="button"
                            className="text-[11.5px] text-destructive hover:underline shrink-0"
                            onClick={() => fetchData()}
                        >
                            {t.dashboard.load_retry}
                        </button>
                    </div>
                )}

                <div
                    ref={scrollParentRef}
                    className={cn('flex-1 overflow-auto', groupedList && 'scroll-pt-7')}
                >
                    <AnimatePresence mode="wait">
                        {(view === 'list' || view === 'favorites' || view === 'trash') && (
                            <motion.div
                                key="list"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.12 }}
                            >
                                {(() => {
                                    const renderRow = (entry: VaultEntry, flatIdx: number) => {
                                        const av = avatarFor(entry.title);
                                        const stop = (e: React.MouseEvent) => e.stopPropagation();
                                        const isHighlighted = flatIdx === highlightedIndex;
                                        const isSelected = selectedIds.has(entry.id);
                                        const subtitle = formatOpsSubtitle(entry);
                                        const tags = normalizeTags(entry.tags ?? []);
                                        const visibleTags = tags.slice(0, 3);
                                        const overflowTags = tags.length - visibleTags.length;
                                        const cliCommand = buildSafeCliCommand(entry);
                                        return (
                                            <div
                                                className={cn(
                                                    'group flex items-center px-4 h-12 cursor-pointer transition-colors border-b border-border/50 select-none',
                                                    selectMode && isSelected
                                                        ? 'bg-brand-soft/50'
                                                        : isHighlighted
                                                          ? 'bg-accent'
                                                          : 'hover:bg-muted/60',
                                                    dragState &&
                                                        dragState.ids.includes(entry.id) &&
                                                        'opacity-50'
                                                )}
                                                onMouseEnter={() => setHighlightedIndex(flatIdx)}
                                                onPointerDown={(e) =>
                                                    handleEntryPointerDown(e, entry)
                                                }
                                                onClick={() => {
                                                    if (suppressClickRef.current) return;
                                                    if (selectMode) {
                                                        toggleSelectId(entry.id);
                                                    } else {
                                                        setSelectedId(entry.id);
                                                        setView('detail');
                                                    }
                                                }}
                                            >
                                                {selectMode && (
                                                    <input
                                                        type="checkbox"
                                                        checked={isSelected}
                                                        onChange={() => toggleSelectId(entry.id)}
                                                        onClick={stop}
                                                        onMouseDown={stop}
                                                        className="mr-2.5 h-3.5 w-3.5 shrink-0 cursor-pointer accent-brand"
                                                        aria-label={entry.title}
                                                    />
                                                )}
                                                <div
                                                    className="h-7 w-7 shrink-0 flex items-center justify-center rounded-md text-[12px] font-semibold mr-3"
                                                    style={av.style}
                                                >
                                                    {av.letter}
                                                </div>

                                                <div className="flex-1 min-w-0 flex items-center gap-2">
                                                    <span className="text-[13.5px] font-medium text-foreground truncate shrink-0 max-w-[45%]">
                                                        {entry.title}
                                                    </span>
                                                    {entry.is_favorite && (
                                                        <Star className="h-3 w-3 text-brand fill-brand shrink-0" />
                                                    )}
                                                    <span className="text-[12.5px] text-muted-foreground truncate min-w-0 flex-1">
                                                        {subtitle}
                                                    </span>
                                                    {visibleTags.length > 0 && (
                                                        <span className="hidden sm:flex items-center gap-1 shrink-0">
                                                            {visibleTags.map((tag) => (
                                                                <span
                                                                    key={tag}
                                                                    className="text-[10.5px] px-1.5 py-0.5 rounded bg-accent/80 text-muted-foreground max-w-[96px] truncate"
                                                                    title={tag}
                                                                >
                                                                    {tag}
                                                                </span>
                                                            ))}
                                                            {overflowTags > 0 && (
                                                                <span className="text-[10.5px] px-1.5 py-0.5 rounded bg-accent/80 text-muted-foreground">
                                                                    +{overflowTags}
                                                                </span>
                                                            )}
                                                        </span>
                                                    )}
                                                </div>

                                                {!selectMode && (
                                                    <div
                                                        className="flex items-center gap-0 shrink-0 ml-2"
                                                        onMouseDown={stop}
                                                        onPointerDown={stop}
                                                    >
                                                        {cliCommand && (
                                                            <button
                                                                type="button"
                                                                className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                                onClick={(e) =>
                                                                    handleCopyCli(e, cliCommand)
                                                                }
                                                                title={t.dashboard.copy_cli}
                                                            >
                                                                <Terminal className="h-3.5 w-3.5" />
                                                            </button>
                                                        )}
                                                        {entry.username && (
                                                            <button
                                                                type="button"
                                                                className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                                onClick={(e) =>
                                                                    handleCopyUsername(
                                                                        e,
                                                                        entry.username!
                                                                    )
                                                                }
                                                                title={
                                                                    t.dashboard?.copy_username ||
                                                                    'Copy Username'
                                                                }
                                                            >
                                                                <User className="h-3.5 w-3.5" />
                                                            </button>
                                                        )}
                                                        <button
                                                            type="button"
                                                            className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                            onClick={(e) =>
                                                                handleCopyPassword(e, entry.id)
                                                            }
                                                            title={
                                                                t.dashboard?.copy_password ||
                                                                'Copy Password'
                                                            }
                                                        >
                                                            <Key className="h-3.5 w-3.5" />
                                                        </button>
                                                        <button
                                                            type="button"
                                                            className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                            onClick={(e) =>
                                                                handleCopyTOTP(e, entry.id)
                                                            }
                                                            title={
                                                                t.dashboard?.copy_totp || 'Copy 2FA'
                                                            }
                                                        >
                                                            <Smartphone className="h-3.5 w-3.5" />
                                                        </button>
                                                        {entry.url && (
                                                            <button
                                                                type="button"
                                                                className="h-7 w-7 rounded-md inline-flex items-center justify-center text-muted-foreground/50 group-hover:text-muted-foreground hover:!text-foreground hover:bg-background transition-colors"
                                                                onClick={(e) =>
                                                                    handleCopyURL(e, entry.url!)
                                                                }
                                                                title={
                                                                    t.dashboard?.copy_url ||
                                                                    'Copy URL'
                                                                }
                                                            >
                                                                <Copy className="h-3.5 w-3.5" />
                                                            </button>
                                                        )}
                                                    </div>
                                                )}
                                            </div>
                                        );
                                    };

                                    const virtualItems = rowVirtualizer.getVirtualItems();
                                    const totalSize = rowVirtualizer.getTotalSize();
                                    return (
                                        <div
                                            style={{
                                                height: totalSize,
                                                position: 'relative',
                                                width: '100%',
                                            }}
                                        >
                                            {virtualItems.map((vi) => {
                                                const item = flatItems[vi.index];
                                                if (!item) return null;
                                                return (
                                                    <div
                                                        key={vi.key}
                                                        ref={(el) => {
                                                            if (item.kind === 'row') {
                                                                if (el)
                                                                    rowRefs.current.set(
                                                                        item.rowIdx,
                                                                        el
                                                                    );
                                                                else
                                                                    rowRefs.current.delete(
                                                                        item.rowIdx
                                                                    );
                                                            }
                                                            rowVirtualizer.measureElement(el);
                                                        }}
                                                        data-index={vi.index}
                                                        style={{
                                                            position: 'absolute',
                                                            top: 0,
                                                            left: 0,
                                                            width: '100%',
                                                            transform: `translateY(${vi.start}px)`,
                                                        }}
                                                    >
                                                        {item.kind === 'header' ? (
                                                            <div className="bg-background/95 backdrop-blur-sm px-4 py-1 text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground/70 border-b border-border/40">
                                                                {item.letter}
                                                            </div>
                                                        ) : (
                                                            renderRow(item.entry, item.rowIdx)
                                                        )}
                                                    </div>
                                                );
                                            })}
                                        </div>
                                    );
                                })()}
                                {currentList.length === 0 && !loading && (
                                    <div className="flex flex-col items-center justify-center py-24 text-muted-foreground">
                                        <div className="h-10 w-10 rounded-lg bg-muted flex items-center justify-center mb-3">
                                            {view === 'trash' ? (
                                                <Trash2 className="h-4 w-4 text-muted-foreground/60" />
                                            ) : (
                                                <Inbox className="h-4 w-4 text-muted-foreground/60" />
                                            )}
                                        </div>
                                        <p className="text-[13px]">
                                            {view === 'trash'
                                                ? t.dashboard.empty_trash
                                                : t.dashboard.no_items}
                                        </p>
                                    </div>
                                )}
                            </motion.div>
                        )}

                        {view === 'create' && (
                            <motion.div
                                key="create"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.12 }}
                                className="max-w-xl mx-auto px-6 py-6"
                            >
                                <CreateEntry
                                    onBack={() => setView('list')}
                                    onSuccess={() => {
                                        triggerRefresh();
                                        setView('list');
                                    }}
                                    existingTags={allTags}
                                    projects={projects}
                                    defaultProjectId={selectedProjectId}
                                />
                            </motion.div>
                        )}

                        {view === 'detail' && selectedId && (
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
                                    onBack={() => {
                                        triggerRefresh();
                                        setSelectedId(null);
                                        setView('list');
                                    }}
                                    onDelete={() => {
                                        triggerRefresh();
                                        setSelectedId(null);
                                        setView('list');
                                    }}
                                    existingTags={allTags}
                                    projects={projects}
                                />
                            </motion.div>
                        )}

                        {view === 'settings' && (
                            <motion.div
                                key="settings"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.12 }}
                                className="px-6 py-6"
                            >
                                <Settings onOpenHandover={() => openHandover([])} />
                            </motion.div>
                        )}

                        {view === 'handover' && (
                            <motion.div
                                key="handover"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                exit={{ opacity: 0 }}
                                transition={{ duration: 0.12 }}
                                className="max-w-2xl mx-auto px-6 py-5 h-full min-h-[520px]"
                            >
                                <HandoverExport
                                    entries={allEntries}
                                    projects={projects}
                                    initialSelectedIds={handoverInitialIds}
                                    onClose={() => {
                                        setHandoverInitialIds([]);
                                        setView('list');
                                    }}
                                />
                            </motion.div>
                        )}
                    </AnimatePresence>
                </div>

                {showBatchToolbar && (
                    <div className="shrink-0 border-t border-border bg-card/95 backdrop-blur px-5 py-2.5 space-y-2">
                        <div className="flex flex-wrap items-center gap-2">
                            <span className="text-[12px] font-medium tabular-nums text-foreground mr-1">
                                {t.dashboard.selected_count.replace(
                                    '{count}',
                                    String(selectedIds.size)
                                )}
                            </span>
                            <button
                                type="button"
                                className="text-[11.5px] text-muted-foreground hover:text-foreground transition-colors"
                                onClick={() =>
                                    setSelectedIds(new Set(currentList.map((entry) => entry.id)))
                                }
                                disabled={currentList.length === 0}
                            >
                                {t.dashboard.select_all}
                            </button>
                            <button
                                type="button"
                                className="text-[11.5px] text-muted-foreground hover:text-foreground transition-colors disabled:opacity-40"
                                onClick={() => setSelectedIds(new Set())}
                                disabled={selectedIds.size === 0}
                            >
                                {t.dashboard.deselect_all}
                            </button>
                            <div className="ml-auto flex flex-wrap items-center gap-1.5">
                                {(
                                    [
                                        ['add_tag', t.dashboard.batch_add_tag],
                                        ['remove_tag', t.dashboard.batch_remove_tag],
                                        ['category', t.dashboard.batch_category],
                                        ['project', t.dashboard.batch_project],
                                    ] as const
                                ).map(([panel, label]) => (
                                    <Button
                                        key={panel}
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        className={cn(
                                            'h-7 px-2.5 text-[11.5px]',
                                            batchPanel === panel &&
                                                'border-brand/30 bg-brand-soft text-brand'
                                        )}
                                        disabled={selectedIds.size === 0 || batchBusy}
                                        onClick={() => openBatchPanel(panel)}
                                    >
                                        {label}
                                    </Button>
                                ))}
                                <Button
                                    type="button"
                                    variant="outline"
                                    size="sm"
                                    className="h-7 px-2.5 text-[11.5px]"
                                    disabled={selectedIds.size === 0 || batchBusy}
                                    onClick={() => openHandover(Array.from(selectedIds))}
                                >
                                    <Share2 className="mr-1 h-3 w-3" />
                                    {t.dashboard.batch_export}
                                </Button>
                            </div>
                        </div>

                        {batchPanel !== 'none' && (
                            <div className="flex items-center gap-2">
                                {batchPanel === 'add_tag' && (
                                    <>
                                        <Input
                                            list="batch-tag-suggestions"
                                            value={batchTagInput}
                                            onChange={(e) => setBatchTagInput(e.target.value)}
                                            placeholder={t.dashboard.batch_tag_placeholder}
                                            className="h-7 w-44 text-[12px]"
                                        />
                                        <datalist id="batch-tag-suggestions">
                                            {allTags.map((tag) => (
                                                <option key={tag} value={tag} />
                                            ))}
                                        </datalist>
                                    </>
                                )}
                                {batchPanel === 'remove_tag' && (
                                    <select
                                        className="bg-transparent border border-border rounded-md px-2 h-7 text-[12px] outline-none focus:ring-1.5 focus:ring-ring focus:ring-offset-2 focus:ring-offset-background"
                                        value={batchTagInput}
                                        onChange={(e) => setBatchTagInput(e.target.value)}
                                        aria-label={t.dashboard.batch_remove_tag}
                                    >
                                        {selectedEntryTags.length === 0 && (
                                            <option value="">—</option>
                                        )}
                                        {selectedEntryTags.map((tag) => (
                                            <option key={tag} value={tag}>
                                                {tag}
                                            </option>
                                        ))}
                                    </select>
                                )}
                                {batchPanel === 'category' && (
                                    <select
                                        className="bg-transparent border border-border rounded-md px-2 h-7 text-[12px] outline-none focus:ring-1.5 focus:ring-ring focus:ring-offset-2 focus:ring-offset-background"
                                        value={batchCategory}
                                        onChange={(e) => setBatchCategory(e.target.value)}
                                        aria-label={t.dashboard.batch_category}
                                    >
                                        {CATEGORIES.map((cat) => (
                                            <option key={cat.id} value={cat.id}>
                                                {t.create[cat.labelKey]}
                                            </option>
                                        ))}
                                    </select>
                                )}
                                {batchPanel === 'project' && (
                                    <select
                                        className="bg-transparent border border-border rounded-md px-2 h-7 text-[12px] outline-none focus:ring-1.5 focus:ring-ring focus:ring-offset-2 focus:ring-offset-background"
                                        value={batchProject}
                                        onChange={(e) => setBatchProject(e.target.value)}
                                        aria-label={t.dashboard.batch_project}
                                    >
                                        {projects.map((project) => (
                                            <option key={project.id} value={project.id}>
                                                {projectLabel(project)}
                                            </option>
                                        ))}
                                    </select>
                                )}
                                <Button
                                    type="button"
                                    size="sm"
                                    className="h-7 px-3 text-[11.5px]"
                                    disabled={selectedIds.size === 0 || batchBusy || !batchValue}
                                    onClick={() => void handleBatchApply()}
                                >
                                    {batchBusy ? (
                                        <Loader2 className="h-3 w-3 animate-spin" />
                                    ) : (
                                        t.dashboard.batch_apply
                                    )}
                                </Button>
                                <button
                                    type="button"
                                    className="h-7 w-7 inline-flex items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-accent transition-colors"
                                    onClick={() => setBatchPanel('none')}
                                    aria-label={t.common.close}
                                >
                                    <X className="h-3.5 w-3.5" />
                                </button>
                            </div>
                        )}
                    </div>
                )}
            </div>

            {dragState && (
                <div
                    className="fixed z-50 pointer-events-none"
                    style={{ left: dragState.x + 14, top: dragState.y + 12 }}
                >
                    <div className="flex items-center gap-2 rounded-md border border-brand/30 bg-card px-2.5 py-1.5 text-[12px] font-medium text-foreground shadow-lg">
                        <span className="max-w-[220px] truncate">{dragState.label}</span>
                        {dragTargetProject && (
                            <span className="text-brand">
                                → {projectLabel(dragTargetProject)}
                            </span>
                        )}
                    </div>
                </div>
            )}
        </div>
    );
}
