import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '../store';

// Auto-backup interval in milliseconds (30 minutes)
const AUTO_BACKUP_INTERVAL = 30 * 60 * 1000;

export function useAutoBackup() {
    const isAuthenticated = useAppStore((state) => state.isAuthenticated);
    const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

    useEffect(() => {
        // Only run when authenticated
        if (!isAuthenticated) {
            if (intervalRef.current) {
                clearInterval(intervalRef.current);
                intervalRef.current = null;
            }
            return;
        }

        // Create initial backup on login
        invoke('create_backup')
            .then(() => console.log('[AutoBackup] Initial backup created'))
            .catch((e) => console.error('[AutoBackup] Failed to create initial backup:', e));

        // Set up interval for periodic backups
        intervalRef.current = setInterval(() => {
            invoke('create_backup')
                .then(() => console.log('[AutoBackup] Scheduled backup created at', new Date().toLocaleString()))
                .catch((e) => console.error('[AutoBackup] Failed to create scheduled backup:', e));
        }, AUTO_BACKUP_INTERVAL);

        return () => {
            if (intervalRef.current) {
                clearInterval(intervalRef.current);
                intervalRef.current = null;
            }
        };
    }, [isAuthenticated]);
}
