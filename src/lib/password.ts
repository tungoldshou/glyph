export interface PasswordOptions {
    length: number;
    uppercase: boolean;
    lowercase: boolean;
    numbers: boolean;
    symbols: boolean;
}

export const defaultOptions: PasswordOptions = {
    length: 16,
    uppercase: true,
    lowercase: true,
    numbers: true,
    symbols: true,
};

export function generatePassword(options: PasswordOptions = defaultOptions): string {
    const charset = {
        uppercase: 'ABCDEFGHIJKLMNOPQRSTUVWXYZ',
        lowercase: 'abcdefghijklmnopqrstuvwxyz',
        numbers: '0123456789',
        symbols: '!@#$%^&*()_+~`|}{[]:;?><,./-=',
    };

    let chars = '';
    if (options.uppercase) chars += charset.uppercase;
    if (options.lowercase) chars += charset.lowercase;
    if (options.numbers) chars += charset.numbers;
    if (options.symbols) chars += charset.symbols;

    if (chars.length === 0) return '';

    let password = '';
    const array = new Uint32Array(options.length);
    crypto.getRandomValues(array);

    for (let i = 0; i < options.length; i++) {
        password += chars[array[i] % chars.length];
    }

    return password;
}

export type PasswordStrength = 0 | 1 | 2 | 3; // Weak, Fair, Good, Strong

export function checkPasswordStrength(password: string): PasswordStrength {
    if (!password) return 0;
    if (password.length < 8) return 0;

    let score = 0;
    if (password.length >= 8) score++;
    if (password.length >= 12) score++;

    const hasNumbers = /\d/.test(password);
    const hasSymbols = /[!@#$%^&*(),.?":{}|<>]/.test(password);
    const hasMixed = /[a-z]/.test(password) && /[A-Z]/.test(password);

    if (hasNumbers || hasSymbols) score++;
    if (hasMixed && hasNumbers && hasSymbols && password.length >= 14) score = 3;

    // Cap at 3
    return Math.min(score, 3) as PasswordStrength;
}
