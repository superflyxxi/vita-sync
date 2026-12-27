import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { SAVES_DIR } from '../config.js';

let cachedSavesMap = null;
let activeScanPromise = null;

export function resolveSafeSavePath(logicalPath) {
  const normalized = path.posix.normalize(logicalPath).replace(/^\/+/, '');
  if (normalized.startsWith('..') || normalized.includes('../')) {
    return null;
  }
  const fullPath = path.join(SAVES_DIR, normalized);
  if (!fullPath.startsWith(SAVES_DIR + path.sep)) {
    return null;
  }
  return { normalized, fullPath };
}

export function refreshSavesCache() {
  if (activeScanPromise) {
    return activeScanPromise;
  }

  activeScanPromise = (async () => {
    console.log(`[CACHE] Refreshing files into memory.`);
    const map = new Map();

    async function walk(dir) {
      const entries = await fsp.readdir(dir, { withFileTypes: true });
      for (const ent of entries) {
        const fullPath = path.join(dir, ent.name);
        if (ent.isDirectory()) {
          await walk(fullPath);
        } else if (ent.isFile()) {
          const rel = path.relative(SAVES_DIR, fullPath).split(path.sep).join('/');
          const stat = await fsp.stat(fullPath);
          const buf = await fsp.readFile(fullPath);
          const sha256 = crypto.createHash('sha256').update(buf).digest('hex');

          map.set(rel, {
            sha256,
            size: stat.size,
            updated_at: Math.floor(stat.mtimeMs),
          });
        }
      }
    }

    await walk(SAVES_DIR);
    cachedSavesMap = map;
    console.log(`[CACHE] Indexed ${cachedSavesMap.size} files into memory.`);
    return cachedSavesMap;
  })().finally(() => {
    activeScanPromise = null;
  });

  return activeScanPromise;
}

export async function getSavesMap() {
  return cachedSavesMap || (await refreshSavesCache());
}

export function updateCacheEntry(normalized, entry) {
  if (cachedSavesMap) {
    cachedSavesMap.set(normalized, entry);
  } else if (activeScanPromise) {
    activeScanPromise.then((map) => map.set(normalized, entry));
  }
}

export function invalidateCache() {
  cachedSavesMap = null;
}

export function fileExists(fullPath) {
  return fs.existsSync(fullPath);
}
