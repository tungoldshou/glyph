import { useAppStore } from '@/store';
import { translations } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import { Database, HelpCircle, Lock, Server, StickyNote } from 'lucide-react';

interface CategorySelectorProps {
    value: string;
    onChange: (value: string) => void;
    className?: string;
}

export const CATEGORIES = [
    { id: 'login', icon: Lock, labelKey: 'cat_login' },
    { id: 'server', icon: Server, labelKey: 'cat_server' },
    { id: 'database', icon: Database, labelKey: 'cat_database' },
    { id: 'secure_note', icon: StickyNote, labelKey: 'cat_secure_note' },
    { id: 'other', icon: HelpCircle, labelKey: 'cat_other' },
] as const;

export default function CategorySelector({ value, onChange, className }: CategorySelectorProps) {
    const language = useAppStore((state) => state.language);
    const t = translations[language];

    return (
        <div className={cn('inline-flex max-w-full flex-wrap gap-1', className)}>
            {CATEGORIES.map((cat) => {
                const Icon = cat.icon;
                const isSelected = value === cat.id;
                const label = t.create[cat.labelKey];

                return (
                    <button
                        key={cat.id}
                        type="button"
                        onClick={() => onChange(cat.id)}
                        className={cn(
                            'flex items-center gap-1 px-2 h-7 text-[11.5px] rounded-md border transition-colors',
                            isSelected
                                ? 'bg-foreground text-background border-foreground'
                                : 'border-border text-muted-foreground hover:text-foreground'
                        )}
                    >
                        <Icon className="h-3 w-3 shrink-0" />
                        {label}
                    </button>
                );
            })}
        </div>
    );
}
