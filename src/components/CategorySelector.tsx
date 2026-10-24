import { useAppStore } from '@/store';
import { translations } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import { Lock, StickyNote, HelpCircle } from 'lucide-react';

interface CategorySelectorProps {
    value: string;
    onChange: (value: string) => void;
    className?: string;
}

export const CATEGORIES = [
    { id: 'login', icon: Lock, labelKey: 'cat_login' },
    { id: 'secure_note', icon: StickyNote, labelKey: 'cat_secure_note' },
    { id: 'other', icon: HelpCircle, labelKey: 'cat_other' },
] as const;

export default function CategorySelector({ value, onChange, className }: CategorySelectorProps) {
    const language = useAppStore((state) => state.language);
    const t = translations[language];

    return (
        <div
            className={cn('inline-flex border border-border rounded-md overflow-hidden', className)}
        >
            {CATEGORIES.map((cat, idx) => {
                const Icon = cat.icon;
                const isSelected = value === cat.id;
                // @ts-ignore
                const label = t.create[cat.labelKey];

                return (
                    <button
                        key={cat.id}
                        type="button"
                        onClick={() => onChange(cat.id)}
                        className={cn(
                            'flex items-center gap-1.5 px-3 h-7 text-[12px] transition-colors',
                            idx > 0 && 'border-l border-border',
                            isSelected
                                ? 'bg-foreground text-background'
                                : 'text-muted-foreground hover:text-foreground'
                        )}
                    >
                        <Icon className="h-3 w-3" />
                        {label}
                    </button>
                );
            })}
        </div>
    );
}
