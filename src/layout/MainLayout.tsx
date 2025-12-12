import { useAppStore } from "../store";
import { Button } from "@/components/ui/button";
import { LogOut } from "lucide-react";

export default function MainLayout({ children }: { children: React.ReactNode }) {
    const setAuthenticated = useAppStore((state) => state.setAuthenticated);

    return (
        <div className="min-h-screen bg-background">
            <header className="border-b">
                <div className="container mx-auto flex h-16 items-center justify-between px-4">
                    <h1 className="text-xl font-bold tracking-tight">RustVault</h1>
                    <Button variant="ghost" size="icon" onClick={() => setAuthenticated(false)}>
                        <LogOut className="h-5 w-5" />
                    </Button>
                </div>
            </header>
            <main className="container mx-auto py-6 px-4">
                {children}
            </main>
        </div>
    );
}
