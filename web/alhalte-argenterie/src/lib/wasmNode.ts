/** Resolves a local WASM artifact path when running under Node.js (Vitest), or `null` in browsers. */
export async function resolveNodeWasmPath(relPath: string): Promise<string | null> {
  const isNode =
    typeof process !== 'undefined' && Boolean(process.versions && process.versions.node);
  if (!isNode) return null;

  const fsName = 'node:fs';
  const pathName = 'node:path';
  const fs = (await import(/* @vite-ignore */ fsName)) as { existsSync: (p: string) => boolean };
  const path = (await import(/* @vite-ignore */ pathName)) as {
    resolve: (...parts: string[]) => string;
  };
  const candidates = [
    path.resolve(process.cwd(), relPath),
    path.resolve(process.cwd(), 'web/alhalte-argenterie', relPath),
  ];
  return candidates.find((p) => fs.existsSync(p)) ?? null;
}

/** Reads a file as bytes under Node.js (used for local WASM initialization in tests). */
export async function readNodeFileBytes(filePath: string): Promise<Uint8Array> {
  const fsName = 'node:fs';
  const fs = (await import(/* @vite-ignore */ fsName)) as {
    readFileSync: (p: string) => Uint8Array;
  };
  return fs.readFileSync(filePath);
}
