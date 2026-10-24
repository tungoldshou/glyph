import { useState, useEffect } from 'react';
import { Button } from '@/components/ui/button';
import { RefreshCw } from 'lucide-react';
import { generatePassword, PasswordOptions, defaultOptions } from '@/lib/password';
import { cn } from '@/lib/utils';
import { useAppStore } from '@/store';

interface PasswordGeneratorProps {
    onSelect: (password: string) => void;
    className?: string;
}

export default function PasswordGenerator({ onSelect, className }: PasswordGeneratorProps) {
    const [password, setPassword] = useState('');
    const [options, setOptions] = useState<PasswordOptions>(defaultOptions);

    const language = useAppStore((state) => state.language);

    const txt = {
        length: language === 'zh' ? '长度' : 'Length',
        uppercase: language === 'zh' ? '大写' : 'A-Z',
        lowercase: language === 'zh' ? '小写' : 'a-z',
        numbers: language === 'zh' ? '数字' : '0-9',
        symbols: language === 'zh' ? '符号' : '#@!',
        use: language === 'zh' ? '使用此密码' : 'Use Password',
    };

    useEffect(() => {
        handleGenerate();
    }, []);

    const handleGenerate = () => {
        setPassword(generatePassword(options));
    };

    return (
        <div
            className={cn(
                'p-4 bg-popover border border-border rounded-md w-[300px] shadow-md',
                className
            )}
        >
            <div className="relative mb-4">
                <div className="w-full border border-border rounded-md p-3 pr-10 font-mono text-[14px] break-all min-h-[50px] flex items-center bg-muted/40 text-foreground">
                    {password}
                </div>
                <Button
                    variant="ghost"
                    size="icon"
                    className="absolute right-1.5 top-1/2 -translate-y-1/2 h-7 w-7 text-muted-foreground hover:text-foreground"
                    onClick={handleGenerate}
                >
                    <RefreshCw className="h-3.5 w-3.5" />
                </Button>
            </div>

            <div className="space-y-3 mb-4">
                <div>
                    <div className="flex justify-between text-[11px] text-muted-foreground mb-1.5">
                        <span>{txt.length}</span>
                        <span className="font-mono text-foreground">{options.length}</span>
                    </div>
                    <input
                        type="range"
                        min="8"
                        max="64"
                        value={options.length}
                        onChange={(e) =>
                            setOptions({ ...options, length: parseInt(e.target.value) })
                        }
                        className="w-full h-1 bg-border rounded-full appearance-none cursor-pointer accent-foreground"
                    />
                </div>

                <div className="grid grid-cols-4 gap-1">
                    {[
                        { key: 'uppercase', label: txt.uppercase },
                        { key: 'lowercase', label: txt.lowercase },
                        { key: 'numbers', label: txt.numbers },
                        { key: 'symbols', label: txt.symbols },
                    ].map((item) => {
                        const active = options[item.key as keyof PasswordOptions];
                        return (
                            <button
                                key={item.key}
                                type="button"
                                className={cn(
                                    'h-7 rounded-md text-[12px] font-mono border transition-colors',
                                    active
                                        ? 'bg-foreground text-background border-foreground'
                                        : 'border-border text-muted-foreground hover:text-foreground'
                                )}
                                onClick={() => {
                                    const key = item.key as keyof PasswordOptions;
                                    const activeCount = Object.keys(options).filter(
                                        (k) => k !== 'length' && options[k as keyof PasswordOptions]
                                    ).length;
                                    if (options[key] && activeCount <= 1) return;
                                    setOptions({ ...options, [key]: !options[key] });
                                }}
                            >
                                {item.label}
                            </button>
                        );
                    })}
                </div>
            </div>

            <Button className="w-full h-8 text-[13px]" onClick={() => onSelect(password)}>
                {txt.use}
            </Button>
        </div>
    );
}
