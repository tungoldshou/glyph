export interface Project {
    id: string;
    name: string;
    created_at: string;
    updated_at: string;
}

export const DEFAULT_PROJECT_ID = 'default';

/** Legacy/migrated rows may have a NULL project_id; the backend places them in `default`. */
export function entryProjectId(entry: { project_id?: string | null }): string {
    return entry.project_id || DEFAULT_PROJECT_ID;
}

export function projectDisplayName(project: Project | undefined, defaultLabel: string): string {
    const name = project?.name?.trim();
    return name || defaultLabel;
}
