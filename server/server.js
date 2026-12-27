import express from 'express';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { pipeline } from 'node:stream/promises';

const PORT = process.env.PORT || 3000;
const API_TOKEN = process.env.API_TOKEN || 'your-secret-token';
const DATA_DIR = process.env.DATA_DIR || path.resolve('./data');
const SAVES_DIR = path.join(DATA_DIR, 'saves');
const HISTORY_DIR = path.join(DATA_DIR, 'history');

fs.mkdirSync(SAVES_DIR, { recursive: true });
fs.mkdirSync(HISTORY_DIR, { recursive: true });

// In-memory cache: Map<logicalPath, { sha256, size, updated_at }>
let cachedSavesMap = null;

const app = express();
app.use(express.json({ limit: '10mb' }));

// Bearer Token Auth Middleware
app.use('/api', (req, res, next) => {
  const auth = req.headers.authorization || '';
  if (auth !== `Bearer ${API_TOKEN}`) {
    return res.status(401).json({ error: 'Unauthorized' });
  }
  next();
});

// Prevent path traversal attacks
function resolveSafeSavePath(logicalPath) {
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

// Walks SAVES_DIR and populates the in-memory cache
async function refreshSavesCache() {
  console.log(`[CACHE] Refreshing cache...`);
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
}

/**
 * POST /api/sync/diff
 * Compares client's manifest against the in-memory cache.
 */
app.post('/api/sync/diff', async (req, res) => {
  const { device_id, last_sync_at, files } = req.body;
  if (!device_id || !Array.isArray(files)) {
    return res.status(400).json({ error: 'Invalid payload' });
  }

  try {
    const server_time = Date.now();
    const isFullScan =
      last_sync_at === undefined || last_sync_at === null || Number(last_sync_at) <= 0;
    const sinceTimestamp = isFullScan ? 0 : Number(last_sync_at);

    const serverMap = cachedSavesMap || (await refreshSavesCache());
    const clientMap = new Map(files.map((f) => [f.path, f]));

    const to_upload = [];
    const to_download = [];

    for (const clientFile of files) {
      const serverFile = serverMap.get(clientFile.path);

      if (!serverFile) {
        to_upload.push(clientFile.path);
        continue;
      }

      if (isFullScan) {
        if (serverFile.sha256 !== clientFile.sha256) {
          to_download.push(clientFile.path);
        }
        continue;
      }

      const serverChangedSinceScan = serverFile.updated_at > sinceTimestamp;
      const clientChangedSinceScan = Boolean(clientFile.modified_since_last_sync);

      // Fast path: neither side changed since last sync (and byte sizes match)
      if (!serverChangedSinceScan && !clientChangedSinceScan && serverFile.size === clientFile.size) {
        continue;
      }

      // If client hashed the file and it matches server's content (e.g. game touched mtime without changing save data), skip
      if (clientFile.sha256 && serverFile.sha256 === clientFile.sha256) {
        continue;
      }

      if (serverChangedSinceScan && !clientChangedSinceScan) {
        to_download.push(clientFile.path);
      } else if (clientChangedSinceScan && !serverChangedSinceScan) {
        to_upload.push(clientFile.path);
      } else {
        to_download.push(clientFile.path);
      }
    }

    for (const [serverPath] of serverMap) {
      if (!clientMap.has(serverPath)) {
        to_download.push(serverPath);
      }
    }

    // Ensure sce_sys/ files download before game data files
    to_download.sort((a, b) => {
      const aSys = a.includes('/sce_sys/') ? 0 : 1;
      const bSys = b.includes('/sce_sys/') ? 0 : 1;
      return aSys - bSys || a.localeCompare(b);
    });

    res.json({ server_time, to_upload, to_download });
  } catch (err) {
    console.error('[DIFF ERROR]', err);
    res.status(500).json({ error: 'Failed to diff saves' });
  }
});

/**
 * PUT /api/files/*
 * Streams raw file upload from Vita, archives previous copy, and updates the in-memory cache.
 */
app.put('/api/files/*', async (req, res) => {
  const logicalPath = req.params[0];
  const deviceId = req.headers['x-device-id'] || 'unknown';
  const resolved = resolveSafeSavePath(logicalPath);

  if (!resolved) {
    return res.status(400).json({ error: 'Invalid file path' });
  }

  const { normalized, fullPath } = resolved;

  try {
    if (fs.existsSync(fullPath)) {
      const ts = new Date().toISOString().replace(/[:.]/g, '-');
      const backupPath = path.join(HISTORY_DIR, ts, normalized);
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

    // Update the in-memory cache directly without rescanning the whole disk
    if (cachedSavesMap) {
      cachedSavesMap.set(normalized, {
        sha256,
        size,
        updated_at: Math.floor(stat.mtimeMs),
      });
    }

    console.log(`[UPLOAD] ${deviceId} -> ${normalized} (${size} B)`);
    res.status(200).json({ ok: true, sha256, size });
  } catch (err) {
    console.error(`[UPLOAD ERROR] ${normalized}:`, err);
    // Invalidate cache on partial/failed write so next diff forces a clean rescan
    cachedSavesMap = null;
    res.status(500).json({ error: 'Failed to store file' });
  }
});

/**
 * GET /api/files/*
 * Streams raw file download to Vita.
 */
app.get('/api/files/*', (req, res) => {
  const logicalPath = req.params[0];
  const resolved = resolveSafeSavePath(logicalPath);

  if (!resolved || !fs.existsSync(resolved.fullPath)) {
    return res.status(404).json({ error: 'File not found' });
  }

  console.log(`[DOWNLOAD] -> ${resolved.normalized}`);
  res.sendFile(resolved.fullPath);
});

const server = app.listen(PORT, '0.0.0.0', async () => {
  console.log(`Saves directory: ${SAVES_DIR}`);
  // Perform initial disk scan on startup before accepting requests
  await refreshSavesCache();
  console.log(`Vita Save Server listening on http://0.0.0:${PORT}`);
});

function shutdown(signal) {
  console.log(`\nReceived ${signal}, shutting down...`);
  server.close(() => process.exit(0));
  setTimeout(() => process.exit(0), 2000).unref();
}

process.on('SIGINT', () => shutdown('SIGINT'));
process.on('SIGTERM', () => shutdown('SIGTERM'));
