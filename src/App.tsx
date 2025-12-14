import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "./store";
import Login from "./pages/Login";
import Dashboard from "./pages/Dashboard";
import { Loader2 } from "lucide-react";
import { Toaster } from "sonner";

import { useAutoLock } from "./hooks/useAutoLock";
import { useAutoBackup } from "./hooks/useAutoBackup";

function App() {
  const [initialized, setInitialized] = useState<boolean | null>(null);
  const isAuthenticated = useAppStore((state) => state.isAuthenticated);

  // Enable auto-lock
  useAutoLock();

  // Enable auto-backup (every 30 minutes + on login)
  useAutoBackup();

  const checkInit = async () => {
    try {
      const init = await invoke<boolean>("is_initialized");
      setInitialized(init);
    } catch (e) {
      console.error("Failed to check initialization", e);
    }
  };

  useEffect(() => {
    checkInit();
  }, []);

  if (initialized === null) {
    return (
      <div className="flex h-screen items-center justify-center bg-background text-foreground">
        <Loader2 className="h-8 w-8 animate-spin text-primary" />
      </div>
    );
  }

  if (!initialized) {
    return (
      <Login
        isSetup={true}
        onSuccess={() => setInitialized(true)}
      />
    );
  }

  if (!isAuthenticated) {
    return (
      <Login
        isSetup={false}
        onSuccess={() => { }} // Store handles auth state
      />
    );
  }

  return (
    <>
      <Toaster
        position="top-center"
        theme="system"
        toastOptions={{
          className: "!w-fit !min-w-0 !justify-center !px-6 !py-2 !rounded-full font-medium backdrop-blur-xl bg-background/80 border border-border/50 shadow-lg mx-auto",
          style: {
            width: 'auto',
            marginLeft: 'auto',
            marginRight: 'auto'
          }
        }}
      />
      <Dashboard />
    </>
  );
}

export default App;
