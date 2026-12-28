import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { pipeline } from 'node:stream/promises';
import { SAVES_DIR } from '../config.js';

// Map<accountId, Map<logicalPath, { sha256, size, updated_at }>>
let cachedSavesMap = null;
let activeScanPromise = null;
const activeAccountScans = new Map();

export function sanitizeAccountId(raw) {
  const cleaned = String(raw || 'default').trim().replace(/[^a-zA-Z0-9_-]/g, '');
  return cleaned || 'default';
}

export function resolveSafeSavePath(accountId, logicalPath) {
  const safeAccount = sanitizeAccountId(accountId);
  const accountRoot = path.join(SAVES_DIR, safeAccount);
  const normalized = path.posix.normalize(logicalPath).replace(/^\/+/, '');
  if (normalized.startsWith('..') || normalized.includes('../')) {
    return null;
  }

  const fullPath = path.join(accountRoot, normalized);
  if (!fullPath.startsWith(accountRoot + path.sep)) {
    return null;
  }

  return { safeAccount, normalized, fullPath };
}

async function hashFileStream(fullPath) {
  const hash = crypto.createHash('sha256');
  await pipeline(fs.createReadStream(fullPath), hash);
  return hash.digest('base64');
}

async function scanAccountDir(safeAccount) {
  const accountRoot = path.join(SAVES_DIR, safeAccount);
  const accountMap = new Map();

  if (!fs.existsSync(accountRoot)) {
    return accountMap;
  }

  async function walk(dir) {
    const entries = await fsp.readdir(dir, { withFileTypes: true });
    for (const ent of entries) {
      const fullPath = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        await walk(fullPath);
      } else if (ent.isFile()) {
        const rel = path.relative(accountRoot, fullPath).split(path.sep).join('/');
        const stat = await fsp.stat(fullPath);
        const sha256 = await hashFileStream(fullPath);

        accountMap.set(rel, {
          sha256,
          size: stat.size,
          updated_at: Math.floor(stat.mtimeMs),
        });
      }
    }
  }

  await walk(accountRoot);
  return accountMap;
}

export function refreshSavesCache() {
  if (activeScanPromise) {
    return activeScanPromise;
  }

  activeScanPromise = (async () => {
    console.log('[CACHE] Refreshing all account files into memory.');
    const rootMap = new Map();
    const entries = await fsp.readdir(SAVES_DIR, { withFileTypes: true });

    for (const ent of entries) {
      if (ent.isDirectory()) {
        const safeAccount = sanitizeAccountId(ent.name);
        const accountMap = await scanAccountDir(safeAccount);
        rootMap.set(safeAccount, accountMap);
      }
    }

    cachedSavesMap = rootMap;
    console.log(`[CACHE] Indexed ${cachedSavesMap.size} account(s) into memory.`);
    return cachedSavesMap;
  })().finally(() => {
    activeScanPromise = null;
  });

  return activeScanPromise;
}

export async function getAccountSavesMap(accountId) {
  const safeAccount = sanitizeAccountId(accountId);
  const rootMap = cachedSavesMap || (await refreshSavesCache());

  if (rootMap.has(safeAccount)) {
    return rootMap.get(safeAccount);
  }

  if (activeAccountScans.has(safeAccount)) {
    return activeAccountScans.get(safeAccount);
  }

  const singleScan = scanAccountDir(safeAccount)
    .then((accountMap) => {
      rootMap.set(safeAccount, accountMap);
      console.log(`[CACHE:${safeAccount}] Indexed ${accountMap.size} files.`);
      return accountMap;
    })
    .finally(() => {
      activeAccountScans.delete(safeAccount);
    });

  activeAccountScans.set(safeAccount, singleScan);
  return singleScan;
}

export function updateCacheEntry(accountId, normalized, entry) {
  const safeAccount = sanitizeAccountId(accountId);
  if (cachedSavesMap) {
    let accountMap = cachedSavesMap.get(safeAccount);
    if (!accountMap) {
      accountMap = new Map();
      cachedSavesMap.set(safeAccount, accountMap);
    }
    accountMap.set(normalized, entry);
  } else if (activeScanPromise) {
    activeScanPromise.then((rootMap) => {
      let accountMap = rootMap.get(safeAccount);
      if (!accountMap) {
        accountMap = new Map();
        rootMap.set(safeAccount, accountMap);
      }
      accountMap.set(normalized, entry);
    });
  }
}

export function invalidateCache(accountId) {
  if (!cachedSavesMap) return;
  if (accountId) {
    const safeAccount = sanitizeAccountId(accountId);
    cachedSavesMap.delete(safeAccount);
    console.log(`[CACHE:${safeAccount}] Invalidated account cache.`);
  } else {
    cachedSavesMap = null;
  }
}

export function fileExists(fullPath) {
  return fs.existsSync(fullPath);
}
