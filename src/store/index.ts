import { create } from 'zustand'
import { persist } from 'zustand/middleware'

export interface VaultEntry {
    id: string
    title: string
    username?: string
    url?: string
    category?: string
    notes_decrypted?: string
    is_favorite: boolean
    deleted_at: string | null
    created_at: string
    updated_at: string
}

interface AppState {
    isAuthenticated: boolean;
    entries: VaultEntry[];
    trashEntries: VaultEntry[];
    language: 'en' | 'zh';
    autoLockDuration: number;
    clipboardClearDuration: number;
    setAuthenticated: (auth: boolean) => void;
    setEntries: (entries: VaultEntry[]) => void;
    setTrashEntries: (entries: VaultEntry[]) => void;
    setLanguage: (lang: 'en' | 'zh') => void;
    setAutoLockDuration: (duration: number) => void;
    setClipboardClearDuration: (duration: number) => void;
}

export const useAppStore = create<AppState>()(
    persist(
        (set) => ({
            isAuthenticated: false,
            entries: [],
            trashEntries: [],
            language: 'en',
            autoLockDuration: 5 * 60 * 1000,
            clipboardClearDuration: 30 * 1000,
            setAuthenticated: (auth) => set({ isAuthenticated: auth }),
            setEntries: (entries) => set({ entries }),
            setTrashEntries: (entries) => set({ trashEntries: entries }),
            setLanguage: (lang) => set({ language: lang }),
            setAutoLockDuration: (duration) => set({ autoLockDuration: duration }),
            setClipboardClearDuration: (duration) => set({ clipboardClearDuration: duration }),
        }),
        {
            name: 'rustvault-storage',
            partialize: (state) => ({
                language: state.language,
                autoLockDuration: state.autoLockDuration,
                clipboardClearDuration: state.clipboardClearDuration,
            }),
        }
    )
)

