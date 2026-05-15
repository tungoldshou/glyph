import { useEffect, useState } from "react";

export function useCapsLock(): boolean {
    const [on, setOn] = useState(false);
    useEffect(() => {
        const update = (e: KeyboardEvent) => setOn(e.getModifierState("CapsLock"));
        window.addEventListener("keydown", update);
        window.addEventListener("keyup", update);
        return () => {
            window.removeEventListener("keydown", update);
            window.removeEventListener("keyup", update);
        };
    }, []);
    return on;
}
