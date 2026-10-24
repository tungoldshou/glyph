import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '../store';

export function useAutoBackup() {
    const isAuthenticated = useAppStore((state) => state.isAuthenticated);
    const autoBackupInterval = useAppStore((state) => state.autoBackupInterval);
    const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

    useEffect(() => {
        const clear = () => {
            if (intervalRef.current) {
                clearInterval(intervalRef.current);
                intervalRef.current = null;
            }
        };

        if (!isAuthenticated || autoBackupInterval <= 0) {
            clear();
            return;
        }

        invoke('create_backup').catch((e) =>
            console.error('[AutoBackup] initial backup failed:', e)
        );

        intervalRef.current = setInterval(() => {
            invoke('create_backup').catch((e) =>
                console.error('[AutoBackup] scheduled backup failed:', e)
            );
        }, autoBackupInterval);

        return clear;
    }, [isAuthenticated, autoBackupInterval]);
}
