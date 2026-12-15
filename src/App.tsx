import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from './store';
import { translations } from '@/lib/i18n';
import Login from './pages/Login';
import Dashboard from './pages/Dashboard';
import { AlertTriangle, Loader2, RotateCw } from 'lucide-react';
import { Toaster } from 'sonner';
import { Button } from '@/components/ui/button';

import { useAutoLock } from './hooks/useAutoLock';
import { useAutoBackup } from './hooks/useAutoBackup';
import { useUpdater } from './hooks/useUpdater';
import { UpdateModal } from '@/components/UpdateBanner';

function App() {
    const [initialized, setInitialized] = useState<boolean | null>(null);
    const [initError, setInitError] = useState<string | null>(null);
    const [retrying, setRetrying] = useState(false);
    const isAuthenticated = useAppStore((state) => state.isAuthenticated);
    const language = useAppStore((state) => state.language);
    const autoCheckUpdates = useAppStore((state) => state.autoCheckUpdates);
    const t = translations[language];

    useAutoLock();
    useAutoBackup();
    useUpdater({ autoCheck: autoCheckUpdates });

    const checkInit = useCallback(async () => {
        setRetrying(true);
        try {
            const init = await invoke<boolean>('is_initialized');
            setInitialized(init);
            setInitError(null);
        } catch (e) {
            console.error('Failed to check initialization', e);
            setInitError(String(e));
            setInitialized(null);
        } finally {
            setRetrying(false);
        }
    }, []);

    useEffect(() => {
        checkInit();
    }, [checkInit]);

    const toaster = (
        <Toaster
            position="bottom-right"
            theme="system"
            toastOptions={{
                className:
                    '!bg-card !border-border !text-foreground !rounded-md !px-3 !py-2 !text-[13px]',
                duration: 2000,
            }}
        />
    );

    if (initError !== null) {
        return (
            <>
                {toaster}
                <UpdateModal />
                <div className="flex h-screen items-center justify-center bg-background text-foreground px-6">
                    <div className="max-w-md w-full text-center">
                        <div className="mx-auto mb-4 h-10 w-10 rounded-lg bg-destructive/10 text-destructive flex items-center justify-center">
                            <AlertTriangle className="h-5 w-5" />
                        </div>
                        <h1 className="text-[15px] font-semibold tracking-tight">
                            {t.app.init_failed_title}
                        </h1>
                        <p className="text-[12.5px] text-muted-foreground mt-1.5">
                            {t.app.init_failed_hint}
                        </p>
                        <p className="text-[11.5px] text-muted-foreground/70 font-mono mt-3 break-all">
                            {initError}
                        </p>
                        <Button
                            variant="outline"
                            size="sm"
                            className="mt-5 h-8 px-3 text-[12.5px]"
                            onClick={checkInit}
                            disabled={retrying}
                        >
                            {retrying ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin mr-1.5" />
                            ) : (
                                <RotateCw className="h-3.5 w-3.5 mr-1.5" />
                            )}
                            {t.common.retry}
                        </Button>
                    </div>
                </div>
            </>
        );
    }

    if (initialized === null) {
        return (
            <div className="flex h-screen items-center justify-center bg-background text-foreground">
                <Loader2 className="h-5 w-5 animate-spin text-muted-foreground" />
            </div>
        );
    }

    return (
        <>
            {toaster}
            <UpdateModal />

            {!initialized ? (
                <Login isSetup={true} onSuccess={() => setInitialized(true)} />
            ) : !isAuthenticated ? (
                <Login isSetup={false} onSuccess={() => {}} />
            ) : (
                <Dashboard />
            )}
        </>
    );
}

export default App;
