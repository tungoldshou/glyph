import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '@/store';

const POLL_INTERVAL_MS = 15_000; // how often to ask backend if we've expired
const HEARTBEAT_THROTTLE_MS = 5_000; // min gap between heartbeat invocations

/**
 * Server-authoritative auto-lock. The backend owns the idle timer, so synthetic
 * browser events injected into the webview can't extend the session — the
 * frontend only sends best-effort heartbeats on real input.
 */
export function useAutoLock() {
    const isAuthenticated = useAppStore((state) => state.isAuthenticated);
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);
    const autoLockDuration = useAppStore((state) => state.autoLockDuration);
    const lastHeartbeatRef = useRef(0);

    useEffect(() => {
        if (!isAuthenticated) return;

        const idleSecs = Math.max(0, Math.floor(autoLockDuration / 1000));

        // Throttled heartbeat — coalesces bursts of activity into at most one
        // IPC per HEARTBEAT_THROTTLE_MS.
        const sendHeartbeat = () => {
            const now = Date.now();
            if (now - lastHeartbeatRef.current < HEARTBEAT_THROTTLE_MS) return;
            lastHeartbeatRef.current = now;
            invoke('heartbeat').catch(() => {
                /* best effort */
            });
        };

        const events: (keyof WindowEventMap)[] = [
            'mousemove',
            'mousedown',
            'keypress',
            'scroll',
            'touchstart',
        ];
        events.forEach((evt) => window.addEventListener(evt, sendHeartbeat));

        const interval = setInterval(async () => {
            try {
                const locked = await invoke<boolean>('check_auto_lock', {
                    idleSecsThreshold: idleSecs,
                });
                if (locked) {
                    setAuthenticated(false);
                }
            } catch {
                /* best effort */
            }
        }, POLL_INTERVAL_MS);

        return () => {
            events.forEach((evt) => window.removeEventListener(evt, sendHeartbeat));
            clearInterval(interval);
        };
    }, [isAuthenticated, autoLockDuration, setAuthenticated]);

    return null;
}
