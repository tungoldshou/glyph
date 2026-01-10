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

  useAutoLock();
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
       <div className="flex h-screen items-center justify-center bg-background text-foreground relative overflow-hidden">
         <div className="absolute inset-0 bg-gradient-to-tr from-primary/10 via-transparent to-primary/5 animate-pulse pointer-events-none" />
         <Loader2 className="h-10 w-10 animate-spin text-primary relative z-10" />
       </div>
     );
   }

  return (
    <>
       <Toaster
         position="top-center"
         theme="system"
         toastOptions={{
           className: "!bg-background/90 !backdrop-blur-xl !border-border !text-foreground !rounded-xl !shadow-lg !px-4 !py-3",
           duration: 2000,
         }}
       />
      
      {!initialized ? (
        <Login
          isSetup={true}
          onSuccess={() => setInitialized(true)}
        />
      ) : !isAuthenticated ? (
        <Login
          isSetup={false}
          onSuccess={() => { }}
        />
      ) : (
        <Dashboard />
      )}
    </>
  );
}

export default App;
