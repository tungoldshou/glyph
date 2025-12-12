import { useEffect, useRef, useCallback } from 'react';
import { useAppStore } from '@/store';

export function useAutoLock() {
    const isAuthenticated = useAppStore((state) => state.isAuthenticated);
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const autoLockDuration = useAppStore((state) => state.autoLockDuration);
    const timerRef = useRef<NodeJS.Timeout | null>(null);

    const logout = useCallback(() => {
        if (isAuthenticated) {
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

        // Initial set
        resetTimer();

        // Listeners for activity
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
    }, [isAuthenticated, resetTimer, autoLockDuration]); // Re-run if duration changes

    return null;
}
