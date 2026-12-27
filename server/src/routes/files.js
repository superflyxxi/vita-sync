import { Router } from 'express';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { pipeline } from 'node:stream/promises';
import { HISTORY_DIR } from '../config.js';
import {
  fileExists,
  invalidateCache,
  resolveSafeSavePath,
  updateCacheEntry,
} from '../services/storage.js';

const router = Router({ mergeParams: true });

router.put('/*', async (req, res) => {
  const { account_id } = req.params;
  const logicalPath = req.params[0];
  const deviceId = req.headers['x-device-id'] || 'unknown';
  const resolved = resolveSafeSavePath(account_id, logicalPath);

  if (!resolved) {
    return res.status(400).json({ error: 'Invalid account or file path' });
  }

  const { safeAccount, normalized, fullPath } = resolved;

  try {
    if (fileExists(fullPath)) {
      const ts = new Date().toISOString().replace(/[:.]/g, '-');
      const backupPath = path.join(HISTORY_DIR, safeAccount, ts, normalized);
      await fsp.mkdir(path.dirname(backupPath), { recursive: true });
      await fsp.copyFile(fullPath, backupPath);
    }

    await fsp.mkdir(path.dirname(fullPath), { recursive: true });

    const hash = crypto.createHash('sha256');
    let size = 0;

    req.on('data', (chunk) => {
      hash.update(chunk);
      size += chunk.length;
    });

    const writeStream = fs.createWriteStream(fullPath);
    await pipeline(req, writeStream);

    const sha256 = hash.digest('hex');
    const stat = await fsp.stat(fullPath);

    updateCacheEntry(safeAccount, normalized, {
      sha256,
      size,
      updated_at: Math.floor(stat.mtimeMs),
    });

    console.log(`[UPLOAD:${safeAccount}] ${deviceId} -> ${normalized} (${size} B)`);
    res.status(200).json({ ok: true, sha256, size });
  } catch (err) {
    console.error(`[UPLOAD ERROR:${safeAccount}] ${normalized}:`, err);
    invalidateCache(safeAccount);
    res.status(500).json({ error: 'Failed to store file' });
  }
});

router.get('/*', (req, res) => {
  const { account_id } = req.params;
  const logicalPath = req.params[0];
  const resolved = resolveSafeSavePath(account_id, logicalPath);

  if (!resolved || !fileExists(resolved.fullPath)) {
    return res.status(404).json({ error: 'File not found' });
  }

  console.log(`[DOWNLOAD:${resolved.safeAccount}] -> ${resolved.normalized}`);
  res.sendFile(resolved.fullPath);
});

export default router;
