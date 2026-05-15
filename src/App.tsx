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
       <div className="flex h-screen items-center justify-center bg-background text-foreground">
         <Loader2 className="h-5 w-5 animate-spin text-muted-foreground" />
       </div>
     );
   }

  return (
    <>
       <Toaster
         position="bottom-right"
         theme="system"
         toastOptions={{
           className: "!bg-card !border-border !text-foreground !rounded-md !px-3 !py-2 !text-[13px]",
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
