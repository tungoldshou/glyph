import { useState, useEffect } from "react";
import { Button } from "@/components/ui/button";
import { RefreshCw } from "lucide-react";
import { generatePassword, PasswordOptions, defaultOptions } from "@/lib/password";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/store";

interface PasswordGeneratorProps {
    onSelect: (password: string) => void;
    className?: string;
}

export default function PasswordGenerator({ onSelect, className }: PasswordGeneratorProps) {
    const [password, setPassword] = useState("");
    const [options, setOptions] = useState<PasswordOptions>(defaultOptions);

    const language = useAppStore((state) => state.language);

    const txt = {
        length: language === 'zh' ? '长度' : 'Length',
        uppercase: language === 'zh' ? '大写 (A-Z)' : 'Uppercase',
        lowercase: language === 'zh' ? '小写 (a-z)' : 'Lowercase',
        numbers: language === 'zh' ? '数字 (0-9)' : 'Numbers',
        symbols: language === 'zh' ? '符号 (!@#)' : 'Symbols',
        generate: language === 'zh' ? '生成' : 'Generate',
        use: language === 'zh' ? '使用此密码' : 'Use Password',
        copied: language === 'zh' ? '已复制' : 'Copied'
    };

    useEffect(() => {
        handleGenerate();
    }, []);

    const handleGenerate = () => {
        setPassword(generatePassword(options));
    };

    return (
        <div className={cn("p-5 bg-popover/95 backdrop-blur-2xl border border-border/50 rounded-2xl shadow-2xl w-[320px] ring-1 ring-black/5 dark:ring-white/10", className)}>
            <div className="relative mb-6 group">
                <div className="w-full bg-secondary/30 border border-border/50 rounded-xl p-4 pr-12 font-mono text-xl font-medium text-center break-all min-h-[60px] flex items-center justify-center shadow-inner text-foreground/90 tracking-wide">
                    {password}
                </div>
                <Button
                    variant="ghost"
                    size="icon"
                    className="absolute right-2 top-1/2 -translate-y-1/2 opacity-60 group-hover:opacity-100 transition-opacity hover:bg-background/80 rounded-lg h-9 w-9"
                    onClick={handleGenerate}
                >
                    <RefreshCw className="h-4 w-4" />
                </Button>
            </div>

            <div className="space-y-5 mb-6">
                <div className="space-y-3">
                    <div className="flex justify-between text-xs text-muted-foreground font-bold uppercase tracking-wider">
                        <span>{txt.length}</span>
                        <span className="bg-primary/10 text-primary px-2 py-0.5 rounded-md">{options.length}</span>
                    </div>
                    <div className="relative flex items-center">
                        <input
                            type="range"
                            min="8"
                            max="64"
                            value={options.length}
                            onChange={(e) => setOptions({ ...options, length: parseInt(e.target.value) })}
                            className="w-full h-1.5 bg-secondary rounded-full appearance-none cursor-pointer accent-primary hover:accent-primary/90"
                        />
                    </div>
                </div>

                <div className="grid grid-cols-2 gap-2.5">
                    {[
                        { key: 'uppercase', label: txt.uppercase, char: 'ABC' },
                        { key: 'lowercase', label: txt.lowercase, char: 'abc' },
                        { key: 'numbers', label: txt.numbers, char: '123' },
                        { key: 'symbols', label: txt.symbols, char: '#@!' }
                    ].map((item) => (
                        <div
                            key={item.key}
                            className={cn(
                                "flex flex-col items-center justify-center p-2.5 rounded-xl border text-xs font-medium cursor-pointer transition-all select-none relative overflow-hidden",
                                options[item.key as keyof PasswordOptions]
                                    ? "bg-primary/10 border-primary/20 text-primary shadow-sm"
                                    : "bg-secondary/20 border-transparent text-muted-foreground hover:bg-secondary/40 hover:text-foreground"
                            )}
                            onClick={() => {
                                const key = item.key as keyof PasswordOptions;
                                const activeCount = Object.keys(options).filter(k => k !== 'length' && options[k as keyof PasswordOptions]).length;
                                if (options[key] && activeCount <= 1) return;

                                setOptions({ ...options, [key]: !options[key] });
                            }}
                        >
                            <span className="opacity-50 text-[10px] mb-0.5 font-mono">{item.char}</span>
                            <span>{item.label}</span>
                            {options[item.key as keyof PasswordOptions] && (
                                <div className="absolute top-1 right-1">
                                    <div className="h-1.5 w-1.5 rounded-full bg-primary" />
                                </div>
                            )}
                        </div>
                    ))}
                </div>
            </div>

            <Button className="w-full font-semibold h-10 rounded-xl shadow-sm hover:shadow-md transition-all" onClick={() => onSelect(password)}>
                {txt.use}
            </Button>
        </div>
    );
}
