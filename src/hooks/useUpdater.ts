import { useEffect, useSyncExternalStore } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { relaunch } from '@tauri-apps/plugin-process';
import { check, type Update } from '@tauri-apps/plugin-updater';

export type UpdateStatus =
    | 'idle'
    | 'checking'
    | 'available'
    | 'up-to-date'
    | 'downloading'
    | 'installing'
    | 'restarting'
    | 'error'
    | 'not-configured';

export interface UpdateState {
    status: UpdateStatus;
    currentVersion: string;
    availableVersion: string | null;
    releaseNotes: string | null;
    releaseDate: string | null;
    progress: number;
    error: string | null;
}

export interface UseUpdaterOptions {
    autoCheck?: boolean;
}

export interface UseUpdaterResult extends UpdateState {
    isModalOpen: boolean;
    checkForUpdates: (manual?: boolean) => Promise<UpdateState>;
    installUpdate: () => Promise<void>;
    openUpdateModal: () => void;
    dismissModal: () => void;
    setModalOpen: (open: boolean) => void;
}

interface UpdaterSnapshot extends UpdateState {
    modalOpen: boolean;
}

const INITIAL_STATE: UpdateState = {
    status: 'idle',
    currentVersion: '',
    availableVersion: null,
    releaseNotes: null,
    releaseDate: null,
    progress: 0,
    error: null,
};

let snapshot: UpdaterSnapshot = { ...INITIAL_STATE, modalOpen: false };
const subscribers = new Set<() => void>();

let pendingUpdate: Update | null = null;
let checkInFlight: Promise<UpdateState> | null = null;
let versionPromise: Promise<void> | null = null;
let autoCheckStarted = false;
let installInProgress = false;

function emitSnapshot(patch: Partial<UpdaterSnapshot>) {
    snapshot = { ...snapshot, ...patch };
    subscribers.forEach((listener) => listener());
}

function currentState(): UpdateState {
    return {
        status: snapshot.status,
        currentVersion: snapshot.currentVersion,
        availableVersion: snapshot.availableVersion,
        releaseNotes: snapshot.releaseNotes,
        releaseDate: snapshot.releaseDate,
        progress: snapshot.progress,
        error: snapshot.error,
    };
}

function extractErrorMessage(err: unknown): string {
    if (typeof err === 'string') return err.trim() || 'Unknown error';
    if (err instanceof Error) return err.message.trim() || 'Unknown error';
    if (typeof err === 'object' && err !== null && 'message' in err) {
        const message = (err as { message?: unknown }).message;
        if (typeof message === 'string' && message.trim()) return message.trim();
    }
    try {
        const text = String(err).trim();
        return text || 'Unknown error';
    } catch {
        return 'Unknown error';
    }
}

function isNotConfiguredError(message: string): boolean {
    return (
        /pubkey/i.test(message) ||
        /public[\s_-]*key/i.test(message) ||
        /minisign/i.test(message) ||
        /empty[\s_-]*key/i.test(message) ||
        /not\s+configured/i.test(message) ||
        /unconfigured/i.test(message) ||
        /no\s+endpoints?/i.test(message) ||
        /does\s+not\s+have\s+any\s+endpoints/i.test(message) ||
        /endpoints?\s+(?:is|are)\s+empty/i.test(message) ||
        /updater\s+config/i.test(message) ||
        /invalid\s+updater/i.test(message) ||
        /plugin\s+updater\s+not\s+(?:found|registered)/i.test(message)
    );
}

function closePendingUpdate() {
    const stale = pendingUpdate;
    pendingUpdate = null;
    if (stale) {
        void stale.close().catch(() => {
            /* best effort */
        });
    }
}

function ensureCurrentVersion(): Promise<void> {
    if (snapshot.currentVersion) return Promise.resolve();
    if (!versionPromise) {
        versionPromise = getVersion()
            .then((version) => {
                const trimmed = version.trim();
                if (trimmed && trimmed !== snapshot.currentVersion) {
                    emitSnapshot({ currentVersion: trimmed });
                }
            })
            .catch(() => {
                /* best effort: running outside Tauri or app info unavailable */
            })
            .finally(() => {
                versionPromise = null;
            });
    }
    return versionPromise;
}

async function runCheck(manual: boolean): Promise<UpdateState> {
    emitSnapshot({ status: 'checking', error: null, progress: 0 });

    try {
        const update = await check();

        if (update) {
            if (pendingUpdate && pendingUpdate !== update) {
                void pendingUpdate.close().catch(() => {
                    /* best effort */
                });
            }
            pendingUpdate = update;
            const patch: Partial<UpdaterSnapshot> = {
                status: 'available',
                availableVersion: update.version ?? null,
                releaseNotes: update.body ?? null,
                releaseDate: update.date ?? null,
                error: null,
                progress: 0,
            };
            if (!snapshot.currentVersion && update.currentVersion) {
                patch.currentVersion = update.currentVersion;
            }
            emitSnapshot(patch);
        } else {
            closePendingUpdate();
            emitSnapshot({
                status: 'up-to-date',
                availableVersion: null,
                releaseNotes: null,
                releaseDate: null,
                error: null,
                progress: 0,
            });
        }
    } catch (err) {
        const message = extractErrorMessage(err);
        if (isNotConfiguredError(message)) {
            closePendingUpdate();
            emitSnapshot({
                status: 'not-configured',
                availableVersion: null,
                releaseNotes: null,
                releaseDate: null,
                error: null,
                progress: 0,
            });
        } else if (manual) {
            emitSnapshot({
                status: 'error',
                error: message,
                progress: 0,
            });
        } else {
            // Silent background check: never surface transient network errors.
            emitSnapshot({
                status: 'idle',
                error: null,
                progress: 0,
            });
        }
    }

    return currentState();
}

/**
 * Check the updater endpoint. `manual` defaults to true so UI-triggered checks
 * surface errors; the background session check explicitly passes false.
 */
export function checkForUpdates(manual = true): Promise<UpdateState> {
    if (installInProgress) return Promise.resolve(currentState());
    if (checkInFlight) {
        if (!manual) return checkInFlight;
        // If a silent background check failed quietly, retry as a manual check.
        return checkInFlight.then((result) =>
            result.status === 'idle' ? checkForUpdates(true) : result
        );
    }
    const promise = runCheck(manual).finally(() => {
        if (checkInFlight === promise) {
            checkInFlight = null;
        }
    });
    checkInFlight = promise;
    return promise;
}

export async function installUpdate(): Promise<void> {
    if (installInProgress) return;
    const update = pendingUpdate;
    if (!update) {
        emitSnapshot({ status: 'error', error: 'No update available', progress: 0 });
        return;
    }

    installInProgress = true;
    let downloaded = 0;
    let contentLength = 0;

    emitSnapshot({ status: 'downloading', progress: 0, error: null });

    try {
        await update.downloadAndInstall((event) => {
            if (event.event === 'Started') {
                downloaded = 0;
                contentLength = event.data.contentLength ?? 0;
                emitSnapshot({ status: 'downloading', progress: 0, error: null });
            } else if (event.event === 'Progress') {
                downloaded += event.data.chunkLength;
                if (contentLength > 0) {
                    const percent = Math.min(
                        100,
                        Math.max(0, Math.round((downloaded / contentLength) * 100))
                    );
                    if (percent !== snapshot.progress) {
                        emitSnapshot({ progress: percent });
                    }
                }
            } else if (event.event === 'Finished') {
                emitSnapshot({ status: 'installing', progress: 100 });
            }
        });
        emitSnapshot({ status: 'restarting', progress: 100, error: null });
        await relaunch();
    } catch (err) {
        emitSnapshot({
            status: 'error',
            error: extractErrorMessage(err),
        });
    } finally {
        installInProgress = false;
    }
}

export function setModalOpen(open: boolean): void {
    if (snapshot.modalOpen === open) return;
    emitSnapshot({ modalOpen: open });
}

export function openUpdateModal(): void {
    setModalOpen(true);
}

export function dismissModal(): void {
    setModalOpen(false);
}

function subscribe(listener: () => void): () => void {
    subscribers.add(listener);
    return () => {
        subscribers.delete(listener);
    };
}

function getSnapshot(): UpdaterSnapshot {
    return snapshot;
}

/**
 * Shared updater state. The module-level store keeps Login, the Dashboard
 * sidebar, and Settings in sync and ensures only one network check runs per
 * session when `autoCheck` is enabled.
 */
export function useUpdater(options?: UseUpdaterOptions): UseUpdaterResult {
    const autoCheck = options?.autoCheck ?? false;
    const state = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);

    useEffect(() => {
        void ensureCurrentVersion();
        if (autoCheck && !autoCheckStarted) {
            autoCheckStarted = true;
            void checkForUpdates(false);
        }
    }, [autoCheck]);

    return {
        status: state.status,
        currentVersion: state.currentVersion,
        availableVersion: state.availableVersion,
        releaseNotes: state.releaseNotes,
        releaseDate: state.releaseDate,
        progress: state.progress,
        error: state.error,
        isModalOpen: state.modalOpen,
        checkForUpdates,
        installUpdate,
        openUpdateModal,
        dismissModal,
        setModalOpen,
    };
}
