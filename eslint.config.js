import js from '@eslint/js';
import globals from 'globals';
import tseslint from 'typescript-eslint';
import reactHooks from 'eslint-plugin-react-hooks';
import prettier from 'eslint-config-prettier';

export default tseslint.config(
    {
        ignores: [
            'dist',
            'node_modules',
            'public',
            'scripts',
            'src-tauri',
            'src-tauri/target',
            'src-tauri/gen',
        ],
    },
    js.configs.recommended,
    ...tseslint.configs.recommended,
    {
        files: ['src/**/*.{ts,tsx}'],
        plugins: {
            'react-hooks': reactHooks,
        },
        languageOptions: {
            ecmaVersion: 2022,
            sourceType: 'module',
            globals: { ...globals.browser },
        },
        rules: {
            ...reactHooks.configs.recommended.rules,

            // `any` appears in a few narrow Tauri IPC interop spots on purpose.
            '@typescript-eslint/no-explicit-any': 'off',
            // Pre-existing `@ts-ignore` comments guard IPC payload shapes that
            // are wider than the local types; converting them is separate work.
            '@typescript-eslint/ban-ts-comment': 'off',
            // Exhaustive deps is valuable but the existing hooks predate it;
            // keeping it off makes lint actionable instead of noise.
            'react-hooks/exhaustive-deps': 'off',
            // `try { ... } catch {}` is the established best-effort idiom here
            // (clipboard writes, optional heartbeat calls).
            'no-empty': ['error', { allowEmptyCatch: true }],
        },
    },
    {
        // Vendored shadcn/ui primitives: they ship unused `asChild` props and
        // `interface X extends Y {}` declarations by design. Keep the rule on
        // everywhere else so real dead code still fails the build.
        files: ['src/components/ui/**/*.tsx'],
        rules: {
            '@typescript-eslint/no-unused-vars': 'off',
            '@typescript-eslint/no-empty-object-type': 'off',
        },
    },
    prettier
);
