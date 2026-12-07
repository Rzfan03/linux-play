import { createEffect, createSignal } from "solid-js";
import type { Session } from "./api";

/** Ambil artwork lewat fetch berheader (bukan <img src>?code=) agar jalur
 *  gambarnya sama persis dengan panggilan API lain. */
export async function fetchArtBlob(
  session: Session,
  path: string | null,
): Promise<string | null> {
  if (!path) return null;
  try {
    const r = await fetch(`${session.base}${path}`, {
      headers: { "x-pair-code": session.code },
      signal: AbortSignal.timeout(8000),
    });
    if (!r.ok) return null;
    const blob = await r.blob();
    return URL.createObjectURL(blob);
  } catch {
    return null;
  }
}

/** Signal object-URL artwork yang berubah mengikuti getter path. */
export function useArtBlob(session: Session, path: () => string | null) {
  const [url, setUrl] = createSignal<string | null>(null);
  createEffect(
    () => path(),
    (p) => {
      let cancelled = false;
      let objectUrl: string | null = null;
      setUrl(null);
      if (p) {
        void fetchArtBlob(session, p).then((u) => {
          if (!cancelled && u) {
            objectUrl = u;
            setUrl(u);
          }
        });
      }
      return () => {
        cancelled = true;
        if (objectUrl) URL.revokeObjectURL(objectUrl);
      };
    },
  );
  return url;
}
