import { useAppStore } from "@/store";
import { translations } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { Lock, StickyNote, HelpCircle } from "lucide-react";

interface CategorySelectorProps {
    value: string;
    onChange: (value: string) => void;
    className?: string;
}

export const CATEGORIES = [
    { id: 'login', icon: Lock, labelKey: 'cat_login' },
    { id: 'secure_note', icon: StickyNote, labelKey: 'cat_secure_note' },
    { id: 'other', icon: HelpCircle, labelKey: 'cat_other' }
] as const;

export default function CategorySelector({ value, onChange, className }: CategorySelectorProps) {
    const language = useAppStore((state) => state.language);
    const t = translations[language];

    return (
        <div className={cn("flex flex-wrap gap-2", className)}>
            {CATEGORIES.map((cat) => {
                const Icon = cat.icon;
                const isSelected = value === cat.id;
                // @ts-ignore - dynamic key access for simplicity in this specific constrained list
                const label = t.create[cat.labelKey];

                return (
                    <div
                        key={cat.id}
                        onClick={() => onChange(cat.id)}
                        className={cn(
                            "flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs font-medium cursor-pointer transition-all border",
                            isSelected
                                ? "bg-primary/10 border-primary text-primary"
                                : "bg-secondary/30 border-border text-muted-foreground hover:bg-secondary/50 hover:text-foreground"
                        )}
                    >
                        <Icon className="h-3 w-3" />
                        {label}
                    </div>
                );
            })}
        </div>
    );
}
