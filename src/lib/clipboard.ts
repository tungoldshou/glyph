import { readText, writeText } from '@tauri-apps/plugin-clipboard-manager';

/**
 * Copy `text` to the clipboard and, when `clearAfterMs > 0`, wipe it again
 * after the delay — but only if the clipboard still holds exactly what we
 * wrote. Blindly writing "" used to destroy whatever the user had copied in
 * the meantime.
 *
 * `onCleared` fires only when the wipe actually happened, so callers can show
 * the "clipboard cleared" toast truthfully.
 */
export async function copyToClipboardSafely(
    text: string,
    clearAfterMs: number,
    onCleared?: () => void
): Promise<void> {
    await writeText(text);

    if (clearAfterMs <= 0) return;

    window.setTimeout(async () => {
        try {
            // readText requires clipboard-manager:allow-read-text; if the ACL
            // denies it we simply leave the clipboard alone (fail closed).
            const current = await readText();
            if (current !== text) return;
            await writeText('');
            onCleared?.();
        } catch {
            /* clipboard busy or read denied — never clobber the user's data */
        }
    }, clearAfterMs);
}
