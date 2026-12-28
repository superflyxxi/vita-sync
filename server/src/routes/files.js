import { Router } from 'express';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { pipeline } from 'node:stream/promises';
import { HISTORY_DIR, MAX_HISTORY_PER_FILE } from '../config.js';
import {
  fileExists,
  getAccountSavesMap,
  invalidateCache,
  resolveSafeSavePath,
  updateCacheEntry,
} from '../services/storage.js';

const router = Router({ mergeParams: true });

// Keep only the newest MAX_HISTORY_PER_FILE snapshots for a given logicalPath
async function pruneFileHistory(safeAccount, normalized) {
  if (MAX_HISTORY_PER_FILE <= 0) return;

  const accountHistoryRoot = path.join(HISTORY_DIR, safeAccount);
  if (!fileExists(accountHistoryRoot)) return;

  const entries = await fsp.readdir(accountHistoryRoot, { withFileTypes: true });
  const snapshots = [];

  for (const ent of entries) {
    if (!ent.isDirectory()) continue;
    const candidate = path.join(accountHistoryRoot, ent.name, normalized);
    if (fileExists(candidate)) {
      snapshots.push({ tsDir: ent.name, fullPath: candidate });
    }
  }

  // ISO timestamps sort lexicographically oldest -> newest
  snapshots.sort((a, b) => a.tsDir.localeCompare(b.tsDir));

  while (snapshots.length > MAX_HISTORY_PER_FILE) {
    const oldest = snapshots.shift();
    await fsp.rm(oldest.fullPath, { force: true });

    // Walk upward and remove empty parent directories inside that timestamp folder
    let dir = path.dirname(oldest.fullPath);
    while (dir.startsWith(accountHistoryRoot + path.sep) && dir !== accountHistoryRoot) {
      const remaining = await fsp.readdir(dir);
      if (remaining.length === 0) {
        await fsp.rmdir(dir);
        dir = path.dirname(dir);
      } else {
        break;
      }
    }
  }
}

router.put('/*path', async (req, res) => {
  const { account_id } = req.params;
  const logicalPath = Array.isArray(req.params.path)
    ? req.params.path.join('/')
    : req.params.path;
  const deviceId = req.headers['x-device-id'] || 'unknown';
  const resolved = resolveSafeSavePath(account_id, logicalPath);

  if (!resolved) {
    return res.status(400).json({ error: 'Invalid account or file path' });
  }

  const { safeAccount, normalized, fullPath } = resolved;
  const tmpPath = `${fullPath}.${process.pid}.${Date.now()}.tmp`;

  try {
    await fsp.mkdir(path.dirname(fullPath), { recursive: true });

    const hash = crypto.createHash('sha256');
    let size = 0;

    req.on('data', (chunk) => {
      hash.update(chunk);
      size += chunk.length;
    });

    // Stream incoming upload to a temporary file on the Linux server first
    await pipeline(req, fs.createWriteStream(tmpPath));
    const sha256 = hash.digest('base64');

    // Check if an existing file has different content before archiving a snapshot
    if (fileExists(fullPath)) {
      const accountMap = await getAccountSavesMap(safeAccount);
      const prevEntry = accountMap.get(normalized);

      if (!prevEntry || prevEntry.sha256 !== sha256) {
        const ts = new Date().toISOString().replace(/[:.]/g, '-');
        const backupPath = path.join(HISTORY_DIR, safeAccount, ts, normalized);
        await fsp.mkdir(path.dirname(backupPath), { recursive: true });
        await fsp.copyFile(fullPath, backupPath);
        await pruneFileHistory(safeAccount, normalized);
      }
    }

    // Atomically move the verified upload into place
    await fsp.rename(tmpPath, fullPath);

    const incomingMtimeMs = Number(req.headers['x-file-mtime']);
    if (Number.isFinite(incomingMtimeMs) && incomingMtimeMs > 0) {
      const mtimeSec = incomingMtimeMs / 1000;
      await fsp.utimes(fullPath, mtimeSec, mtimeSec);
    }

    const stat = await fsp.stat(fullPath);
    const updated_at = Math.floor(stat.mtimeMs);

    updateCacheEntry(safeAccount, normalized, {
      sha256,
      size,
      updated_at,
    });

    console.log(`[UPLOAD:${safeAccount}] ${deviceId} -> ${normalized} (${size} B)`);
    res.status(200).json({ ok: true, sha256, size });
  } catch (err) {
    console.error(`[UPLOAD ERROR:${safeAccount}] ${normalized}:`, err);
    await fsp.rm(tmpPath, { force: true }).catch(() => {});
    invalidateCache(safeAccount);
    res.status(500).json({ error: 'Failed to store file' });
  }
});

router.get('/*path', async (req, res) => {
  const { account_id } = req.params;
  const logicalPath = Array.isArray(req.params.path)
    ? req.params.path.join('/')
    : req.params.path;
  const resolved = resolveSafeSavePath(account_id, logicalPath);

  if (!resolved || !fileExists(resolved.fullPath)) {
    return res.status(404).json({ error: 'File not found' });
  }

  try {
    const stat = await fsp.stat(resolved.fullPath);
    res.setHeader('X-File-Mtime', Math.floor(stat.mtimeMs).toString());
    console.log(`[DOWNLOAD:${resolved.safeAccount}] -> ${resolved.normalized}`);
    res.sendFile(resolved.fullPath);
  } catch (err) {
    console.error(`[DOWNLOAD ERROR:${resolved.safeAccount}] ${resolved.normalized}:`, err);
    res.status(500).json({ error: 'Failed to read file' });
  }
});

export default router;
