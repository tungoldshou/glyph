const HUES = [212, 160, 25, 270, 330, 180, 0, 50, 238, 140];

export function avatarFor(title: string): {
    letter: string;
    style: React.CSSProperties;
} {
    const trimmed = title.trim();
    const first = trimmed.charAt(0).toUpperCase() || "?";
    let hash = 0;
    for (let i = 0; i < trimmed.length; i++) {
        hash = (hash * 31 + trimmed.charCodeAt(i)) >>> 0;
    }
    const hue = HUES[hash % HUES.length];
    return {
        letter: first,
        style: {
            backgroundColor: `hsl(${hue} var(--avatar-bg-s) var(--avatar-bg-l))`,
            color: `hsl(${hue} var(--avatar-fg-s) var(--avatar-fg-l))`,
        },
    };
}
