import { useEffect, useRef, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '@/store';

export function useAutoLock() {
    const isAuthenticated = useAppStore((state) => state.isAuthenticated);
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const autoLockDuration = useAppStore((state) => state.autoLockDuration);
    const timerRef = useRef<NodeJS.Timeout | null>(null);

    const logout = useCallback(async () => {
        if (isAuthenticated) {
            try {
                await invoke('logout');
            } catch (e) {
                console.error('Failed to clear backend key:', e);
            }
            setAuthenticated(false);
        }
    }, [isAuthenticated, setAuthenticated]);

    const resetTimer = useCallback(() => {
        if (timerRef.current) {
            clearTimeout(timerRef.current);
        }
        if (isAuthenticated && autoLockDuration > 0) {
            timerRef.current = setTimeout(logout, autoLockDuration);
        }
    }, [isAuthenticated, logout, autoLockDuration]);

    useEffect(() => {
        if (!isAuthenticated) return;

        resetTimer();

        const events = ['mousemove', 'mousedown', 'keypress', 'scroll', 'touchstart'];

        const handleActivity = () => {
            resetTimer();
        };

        events.forEach(event => {
            window.addEventListener(event, handleActivity);
        });

        return () => {
            if (timerRef.current) {
                clearTimeout(timerRef.current);
            }
            events.forEach(event => {
                window.removeEventListener(event, handleActivity);
            });
        };
    }, [isAuthenticated, resetTimer, autoLockDuration]);

    return null;
}
