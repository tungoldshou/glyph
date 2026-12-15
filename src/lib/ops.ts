export const DB_ENGINES = [
    { id: 'mysql', label: 'MySQL', defaultPort: '3306' },
    { id: 'postgresql', label: 'PostgreSQL', defaultPort: '5432' },
    { id: 'redis', label: 'Redis', defaultPort: '6379' },
    { id: 'mongodb', label: 'MongoDB', defaultPort: '27017' },
    { id: 'sqlserver', label: 'SQL Server', defaultPort: '1433' },
    { id: 'oracle', label: 'Oracle', defaultPort: '1521' },
    { id: 'clickhouse', label: 'ClickHouse', defaultPort: '8123' },
    { id: 'other', label: 'Other', defaultPort: '' },
] as const;

export type DbEngineId = (typeof DB_ENGINES)[number]['id'];

type DbEngine = (typeof DB_ENGINES)[number];

export interface OpsCommandEntry {
    category?: string | null;
    host?: string | null;
    port?: string | null;
    username?: string | null;
    db_engine?: string | null;
    db_name?: string | null;
}

export interface OpsDsnEntry {
    host?: string | null;
    port?: string | null;
    username?: string | null;
    password?: string | null;
    db_engine?: string | null;
    db_name?: string | null;
}

export interface OpsSubtitleEntry {
    category?: string | null;
    username?: string | null;
    url?: string | null;
    host?: string | null;
    port?: string | null;
    db_engine?: string | null;
    db_name?: string | null;
}

const DSN_SCHEMES: Record<string, string> = {
    mysql: 'mysql',
    postgresql: 'postgresql',
    redis: 'redis',
    mongodb: 'mongodb',
    sqlserver: 'sqlserver',
    oracle: 'oracle',
    clickhouse: 'clickhouse',
};

const SHELL_SAFE_RE = /^[A-Za-z0-9_@%+=:,./-]+$/;

function normalizeCategory(category?: string | null): string {
    return (category ?? '').trim().toLowerCase();
}

function normalizeEngineId(engine?: string | null): string {
    return (engine ?? '').trim().toLowerCase();
}

function findDbEngine(engine?: string | null): DbEngine | undefined {
    const id = normalizeEngineId(engine);
    if (!id) return undefined;
    return DB_ENGINES.find((item) => item.id === id);
}

/** Default port for a category, using the engine catalog for databases. */
export function defaultPortForCategory(category?: string | null, dbEngine?: string | null): string {
    const kind = normalizeCategory(category);
    if (kind === 'server') return '22';
    if (kind === 'database') return findDbEngine(dbEngine)?.defaultPort ?? '';
    return '';
}

/** Human-readable database engine label, falling back to the raw value. */
export function dbEngineLabel(engine?: string | null): string {
    const match = findDbEngine(engine);
    if (match) return match.label;
    const raw = (engine ?? '').trim();
    return raw || 'Other';
}

/**
 * Quote a value for a POSIX shell, leaving plain tokens untouched. Embedded
 * single quotes are escaped with the standard `'\''` sequence.
 */
export function shellQuoteSingle(value: string): string {
    if (value.length === 0) return "''";
    if (SHELL_SAFE_RE.test(value)) return value;
    return `'${value.replace(/'/g, "'\\''")}'`;
}

/**
 * Build a copy-pasteable shell command for a server or database entry.
 * Passwords are intentionally never embedded so shell history stays clean.
 */
export function buildSafeCliCommand(entry: OpsCommandEntry): string | null {
    const host = (entry.host ?? '').trim();
    if (!host) return null;

    const category = normalizeCategory(entry.category);
    const port = (entry.port ?? '').trim();
    const username = (entry.username ?? '').trim();
    const dbName = (entry.db_name ?? '').trim();
    const engine = normalizeEngineId(entry.db_engine);
    const quotedHost = shellQuoteSingle(host);

    if (category === 'server') {
        const target = shellQuoteSingle(username ? `${username}@${host}` : host);
        const parts = ['ssh', target];
        if (port && port !== '22') {
            parts.push('-p', shellQuoteSingle(port));
        }
        return parts.join(' ');
    }

    if (category !== 'database') return null;

    switch (engine) {
        case 'mysql': {
            const effectivePort = port || '3306';
            const parts = ['mysql', '-h', quotedHost, '-P', shellQuoteSingle(effectivePort)];
            if (username) parts.push('-u', shellQuoteSingle(username));
            parts.push('-p');
            if (dbName) parts.push(shellQuoteSingle(dbName));
            return parts.join(' ');
        }
        case 'postgresql': {
            const effectivePort = port || '5432';
            const parts = ['psql', '-h', quotedHost, '-p', shellQuoteSingle(effectivePort)];
            if (username) parts.push('-U', shellQuoteSingle(username));
            if (dbName) parts.push('-d', shellQuoteSingle(dbName));
            return parts.join(' ');
        }
        case 'redis': {
            const effectivePort = port || '6379';
            const parts = ['redis-cli', '-h', quotedHost, '-p', shellQuoteSingle(effectivePort)];
            if (username) parts.push('--user', shellQuoteSingle(username));
            parts.push('--askpass');
            return parts.join(' ');
        }
        case 'mongodb': {
            const effectivePort = port || '27017';
            const uri = `mongodb://${host}:${effectivePort}${dbName ? `/${dbName}` : ''}`;
            const parts = ['mongosh', shellQuoteSingle(uri)];
            if (username) parts.push('--username', shellQuoteSingle(username));
            return parts.join(' ');
        }
        case 'sqlserver': {
            const effectivePort = port || '1433';
            const parts = ['sqlcmd', '-S', shellQuoteSingle(`${host},${effectivePort}`)];
            if (username) parts.push('-U', shellQuoteSingle(username));
            if (dbName) parts.push('-d', shellQuoteSingle(dbName));
            return parts.join(' ');
        }
        case 'oracle': {
            const effectivePort = port || '1521';
            const connect = `@//${host}:${effectivePort}${dbName ? `/${dbName}` : ''}`;
            const target = username ? `${username}${connect}` : connect;
            return ['sqlplus', shellQuoteSingle(target)].join(' ');
        }
        case 'clickhouse': {
            const effectivePort = port || '9000';
            const parts = [
                'clickhouse-client',
                '--host',
                quotedHost,
                '--port',
                shellQuoteSingle(effectivePort),
            ];
            if (username) parts.push('--user', shellQuoteSingle(username));
            parts.push('--ask-password');
            if (dbName) parts.push('--database', shellQuoteSingle(dbName));
            return parts.join(' ');
        }
        default: {
            const target = port ? `${host}:${port}` : host;
            return shellQuoteSingle(target);
        }
    }
}

/**
 * Build a full connection URI (including URL-encoded credentials) for database
 * clients such as DBeaver, DataGrip, or Navicat.
 */
export function buildDatabaseDsn(entry: OpsDsnEntry): string | null {
    const host = (entry.host ?? '').trim();
    if (!host) return null;

    const engine = normalizeEngineId(entry.db_engine);
    const scheme = DSN_SCHEMES[engine] ?? 'db';
    const port = (entry.port ?? '').trim();
    const dbName = (entry.db_name ?? '').trim();
    const username = (entry.username ?? '').trim();
    const password = entry.password ?? '';

    let auth = '';
    if (username || password) {
        if (username) {
            auth = encodeURIComponent(username);
        }
        if (password) {
            auth += `:${encodeURIComponent(password)}`;
        }
        auth += '@';
    }

    const portPart = port ? `:${port}` : '';
    const dbPart = dbName ? `/${encodeURIComponent(dbName)}` : '';
    return `${scheme}://${auth}${host}${portPart}${dbPart}`;
}

/** Compact one-line summary shown in entry lists and detail headers. */
export function formatOpsSubtitle(entry: OpsSubtitleEntry): string {
    const category = normalizeCategory(entry.category);
    const host = (entry.host ?? '').trim();
    const port = (entry.port ?? '').trim();
    const username = (entry.username ?? '').trim();
    const url = (entry.url ?? '').trim();
    const dbName = (entry.db_name ?? '').trim();

    if (category === 'server') {
        if (!host) return username || url || '';
        const portPart = port ? `:${port}` : '';
        const userPart = username ? `${username}@` : '';
        return `${userPart}${host}${portPart}`;
    }

    if (category === 'database') {
        if (!host) return username || url || '';
        const engine = dbEngineLabel(entry.db_engine);
        const portPart = port ? `:${port}` : '';
        const dbPart = dbName ? `/${dbName}` : '';
        return `${engine} · ${host}${portPart}${dbPart}`;
    }

    return username || url || '';
}

/** Trim tags, drop empties, and deduplicate while preserving order. */
export function normalizeTags(tags: string[]): string[] {
    const seen = new Set<string>();
    const result: string[] = [];
    for (const tag of tags) {
        const cleaned = tag.trim();
        if (!cleaned || seen.has(cleaned)) continue;
        seen.add(cleaned);
        result.push(cleaned);
    }
    return result;
}
