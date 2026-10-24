import { create } from 'zustand';
import { persist } from 'zustand/middleware';

export interface VaultEntry {
    id: string;
    title: string;
    username?: string;
    url?: string;
    category?: string;
    is_favorite: boolean;
    deleted_at: string | null;
    created_at: string;
    updated_at: string;
}

export type SortMode = 'alpha' | 'recent';

interface AppState {
    isAuthenticated: boolean;
    language: 'en' | 'zh';
    autoLockDuration: number;
    clipboardClearDuration: number;
    autoBackupInterval: number;
    sortMode: SortMode;
    setAuthenticated: (auth: boolean) => void;
    setLanguage: (lang: 'en' | 'zh') => void;
    setAutoLockDuration: (duration: number) => void;
    setClipboardClearDuration: (duration: number) => void;
    setAutoBackupInterval: (duration: number) => void;
    setSortMode: (mode: SortMode) => void;
}

export const useAppStore = create<AppState>()(
    persist(
        (set) => ({
            isAuthenticated: false,
            language: 'en',
            autoLockDuration: 5 * 60 * 1000,
            clipboardClearDuration: 30 * 1000,
            autoBackupInterval: 30 * 60 * 1000,
            sortMode: 'alpha' as SortMode,
            setAuthenticated: (auth) => set({ isAuthenticated: auth }),
            setLanguage: (lang) => set({ language: lang }),
            setAutoLockDuration: (duration) => set({ autoLockDuration: duration }),
            setClipboardClearDuration: (duration) => set({ clipboardClearDuration: duration }),
            setAutoBackupInterval: (duration) => set({ autoBackupInterval: duration }),
            setSortMode: (mode) => set({ sortMode: mode }),
        }),
        {
            name: 'glyph-storage',
            partialize: (state) => ({
                language: state.language,
                autoLockDuration: state.autoLockDuration,
                clipboardClearDuration: state.clipboardClearDuration,
                autoBackupInterval: state.autoBackupInterval,
                sortMode: state.sortMode,
            }),
        }
    )
);
