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

    // Simple robust translation fallback since we are adding new keys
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
        <div className={cn("p-4 bg-popover/95 backdrop-blur-xl border border-border/50 rounded-xl shadow-xl w-[320px]", className)}>
            {/* Display */}
            <div className="relative mb-4 group">
                <div className="w-full bg-secondary/50 border border-border/50 rounded-lg p-3 pr-10 font-mono text-lg text-center break-all min-h-[50px] flex items-center justify-center">
                    {password}
                </div>
                <Button
                    variant="ghost"
                    size="icon"
                    className="absolute right-2 top-1/2 -translate-y-1/2 opacity-50 group-hover:opacity-100 transition-opacity"
                    onClick={handleGenerate}
                >
                    <RefreshCw className="h-4 w-4" />
                </Button>
            </div>

            {/* Controls */}
            <div className="space-y-4 mb-4">
                <div className="space-y-2">
                    <div className="flex justify-between text-xs text-muted-foreground font-medium uppercase tracking-wider">
                        <span>{txt.length}</span>
                        <span>{options.length}</span>
                    </div>
                    <input
                        type="range"
                        min="8"
                        max="64"
                        value={options.length}
                        onChange={(e) => setOptions({ ...options, length: parseInt(e.target.value) })}
                        className="w-full h-1.5 bg-secondary rounded-lg appearance-none cursor-pointer accent-primary"
                    />
                </div>

                <div className="grid grid-cols-2 gap-2">
                    {[
                        { key: 'uppercase', label: txt.uppercase },
                        { key: 'lowercase', label: txt.lowercase },
                        { key: 'numbers', label: txt.numbers },
                        { key: 'symbols', label: txt.symbols }
                    ].map((item) => (
                        <div
                            key={item.key}
                            className={cn(
                                "flex items-center justify-center p-2 rounded-md border text-xs font-medium cursor-pointer transition-all select-none",
                                options[item.key as keyof PasswordOptions]
                                    ? "bg-primary/10 border-primary/50 text-primary"
                                    : "bg-secondary/20 border-transparent text-muted-foreground hover:bg-secondary/40"
                            )}
                            onClick={() => {
                                // Prevent disabling all options
                                const key = item.key as keyof PasswordOptions;
                                const activeCount = Object.keys(options).filter(k => k !== 'length' && options[k as keyof PasswordOptions]).length;
                                if (options[key] && activeCount <= 1) return;

                                setOptions({ ...options, [key]: !options[key] });
                            }}
                        >
                            {item.label}
                        </div>
                    ))}
                </div>
            </div>

            {/* Actions */}
            <Button className="w-full font-semibold" onClick={() => onSelect(password)}>
                {txt.use}
            </Button>
        </div>
    );
}
