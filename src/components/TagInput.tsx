import { useMemo, useRef, useState } from 'react';
import { Plus, Tag, X } from 'lucide-react';
import { cn } from '@/lib/utils';
import { normalizeTags } from '@/lib/ops';

export interface TagInputProps {
    value: string[];
    onChange: (tags: string[]) => void;
    suggestions?: string[];
    placeholder?: string;
    className?: string;
}

export function TagInput({
    value,
    onChange,
    suggestions = [],
    placeholder,
    className,
}: TagInputProps) {
    const [input, setInput] = useState('');
    const [focused, setFocused] = useState(false);
    const inputRef = useRef<HTMLInputElement>(null);

    const normalizedValue = useMemo(() => normalizeTags(value), [value]);

    const unusedSuggestions = useMemo(() => {
        const used = new Set(normalizedValue.map((tag) => tag.toLowerCase()));
        return normalizeTags(suggestions).filter((tag) => !used.has(tag.toLowerCase()));
    }, [normalizedValue, suggestions]);

    const query = input.trim().toLowerCase();
    const filteredSuggestions = useMemo(() => {
        if (!query) return unusedSuggestions;
        return unusedSuggestions.filter((tag) => tag.toLowerCase().includes(query));
    }, [unusedSuggestions, query]);

    const showSuggestions = focused && filteredSuggestions.length > 0;

    const commit = (raw: string) => {
        const cleaned = raw.trim();
        if (!cleaned) return;
        const next = normalizeTags([...normalizedValue, cleaned]);
        if (next.length !== normalizedValue.length) {
            onChange(next);
        }
        setInput('');
    };

    const removeTag = (index: number) => {
        onChange(normalizedValue.filter((_, i) => i !== index));
        inputRef.current?.focus();
    };

    const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
        if (e.nativeEvent.isComposing) return;

        if (e.key === 'Enter' || e.key === ',') {
            e.preventDefault();
            commit(input);
        } else if (e.key === 'Backspace' && input.length === 0 && normalizedValue.length > 0) {
            e.preventDefault();
            onChange(normalizedValue.slice(0, -1));
        }
    };

    return (
        <div className={cn('relative', className)}>
            <div
                className="flex min-h-8 w-full flex-wrap items-center gap-1.5 rounded-md border border-input bg-transparent px-2 py-1 text-sm transition-colors focus-within:ring-1.5 focus-within:ring-ring focus-within:ring-offset-2 focus-within:ring-offset-background"
                onClick={() => inputRef.current?.focus()}
            >
                {normalizedValue.map((tag, index) => (
                    <span
                        key={`${tag}-${index}`}
                        className="inline-flex max-w-full items-center gap-1 rounded bg-accent px-2 py-0.5 text-[11.5px] text-foreground"
                    >
                        <span className="truncate">{tag}</span>
                        <button
                            type="button"
                            tabIndex={-1}
                            aria-label={`Remove ${tag}`}
                            className="rounded-sm text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none"
                            onClick={(e) => {
                                e.stopPropagation();
                                removeTag(index);
                            }}
                        >
                            <X className="h-3 w-3" />
                        </button>
                    </span>
                ))}
                <input
                    ref={inputRef}
                    type="text"
                    value={input}
                    onChange={(e) => setInput(e.target.value)}
                    onKeyDown={handleKeyDown}
                    onFocus={() => setFocused(true)}
                    onBlur={() => setFocused(false)}
                    placeholder={normalizedValue.length === 0 ? placeholder : undefined}
                    className="h-6 min-w-[80px] flex-1 border-0 bg-transparent px-0.5 text-[13px] text-foreground placeholder:text-muted-foreground focus:outline-none focus-visible:outline-none"
                />
            </div>

            {showSuggestions && (
                <div className="absolute left-0 right-0 top-full z-30 mt-1 max-h-44 overflow-y-auto rounded-md border border-border bg-popover p-1 shadow-md">
                    {filteredSuggestions.map((suggestion) => (
                        <button
                            key={suggestion}
                            type="button"
                            className="flex w-full items-center justify-between gap-2 rounded px-2 py-1.5 text-left text-[12.5px] text-popover-foreground transition-colors hover:bg-accent"
                            onMouseDown={(e) => e.preventDefault()}
                            onClick={() => {
                                commit(suggestion);
                                inputRef.current?.focus();
                            }}
                        >
                            <span className="flex min-w-0 items-center gap-1.5">
                                <Tag className="h-3 w-3 shrink-0 text-muted-foreground" />
                                <span className="truncate">{suggestion}</span>
                            </span>
                            <Plus className="h-3 w-3 shrink-0 text-muted-foreground" />
                        </button>
                    ))}
                </div>
            )}
        </div>
    );
}

export default TagInput;
