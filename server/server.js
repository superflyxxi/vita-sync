import express from 'express';
import { DatabaseSync as Database } from 'node:sqlite';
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

// Initialize SQLite state database
const db = new Database(path.join(DATA_DIR, 'sync.db'));
db.exec('PRAGMA journal_mode = WAL;');
db.exec(`
  CREATE TABLE IF NOT EXISTS files (
    path TEXT PRIMARY KEY,
    sha256 TEXT NOT NULL,
    size INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    updated_at INTEGER NOT NULL
  );
  CREATE TABLE IF NOT EXISTS device_sync_state (
    device_id TEXT NOT NULL,
    path TEXT NOT NULL,
    last_synced_sha256 TEXT NOT NULL,
    PRIMARY KEY (device_id, path)
  );
`);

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

/**
 * POST /api/sync/diff
 * Compares client's current file hashes against server state + device's last known hash.
 */
app.post('/api/sync/diff', (req, res) => {
  const { device_id, files } = req.body;
  if (!device_id || !Array.isArray(files)) {
    return res.status(400).json({ error: 'Invalid payload' });
  }

  const serverRows = db.prepare('SELECT * FROM files').all();
  const serverMap = new Map(serverRows.map((r) => [r.path, r]));

  const deviceRows = db
    .prepare('SELECT path, last_synced_sha256 FROM device_sync_state WHERE device_id = ?')
    .all(device_id);
  const deviceLastMap = new Map(deviceRows.map((r) => [r.path, r.last_synced_sha256]));

  const clientMap = new Map(files.map((f) => [f.path, f]));
  const to_upload = [];
  const to_download = [];

  // 1. Check files present on the Vita client
  for (const clientFile of files) {
    const serverFile = serverMap.get(clientFile.path);
    const lastKnownHash = deviceLastMap.get(clientFile.path);

    if (!serverFile) {
      // Brand new file on this Vita -> upload to server
      to_upload.push(clientFile.path);
    } else if (serverFile.sha256 === clientFile.sha256) {
      // Already identical -> ensure device_sync_state is up to date
      db.prepare(`
        INSERT INTO device_sync_state (device_id, path, last_synced_sha256)
        VALUES (?, ?, ?)
        ON CONFLICT(device_id, path) DO UPDATE SET last_synced_sha256 = excluded.last_synced_sha256
      `).run(device_id, clientFile.path, clientFile.sha256);
    } else if (lastKnownHash === serverFile.sha256) {
      // Server hasn't changed since this Vita last synced, so this Vita has newer local progress
      to_upload.push(clientFile.path);
    } else if (lastKnownHash === clientFile.sha256) {
      // This Vita hasn't changed locally, while the other Vita uploaded a newer version
      to_download.push(clientFile.path);
    } else {
      // Both Vitas modified the file independently -> server wins (older server copy is backed up)
      to_download.push(clientFile.path);
    }
  }

  // 2. Check files on the server that don't exist yet on this Vita
  for (const [serverPath] of serverMap) {
    if (!clientMap.has(serverPath)) {
      to_download.push(serverPath);
    }
  }

  // Ensure sce_sys/ files download BEFORE game data files on new Vita save folders
  to_download.sort((a, b) => {
    const aSys = a.includes('/sce_sys/') ? 0 : 1;
    const bSys = b.includes('/sce_sys/') ? 0 : 1;
    return aSys - bSys || a.localeCompare(b);
  });

  res.json({ to_upload, to_download });
});

/**
 * PUT /api/files/*
 * Streams raw file upload from Vita, archives previous version, and updates SQLite hash.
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
    // Snapshot existing server version into history/<timestamp>/ before overwriting
    if (fs.existsSync(fullPath)) {
      const ts = new Date().toISOString().replace(/[:.]/g, '-');
      const backupPath = path.join(HISTORY_DIR, ts, normalized);
      await fsp.mkdir(path.dirname(backupPath), { recursive: true });
      await fsp.copyFile(fullPath, backupPath);
    }

    await fsp.mkdir(path.dirname(fullPath), { recursive: true });

    // Stream request directly to disk while computing SHA-256 on the fly
    const hash = crypto.createHash('sha256');
    let size = 0;

    req.on('data', (chunk) => {
      hash.update(chunk);
      size += chunk.length;
    });

    const writeStream = fs.createWriteStream(fullPath);
    await pipeline(req, writeStream);

    const sha256 = hash.digest('hex');
    const now = Date.now();

    db.prepare(`
      INSERT INTO files (path, sha256, size, updated_by, updated_at)
      VALUES (?, ?, ?, ?, ?)
      ON CONFLICT(path) DO UPDATE SET
        sha256 = excluded.sha256,
        size = excluded.size,
        updated_by = excluded.updated_by,
        updated_at = excluded.updated_at
    `).run(normalized, sha256, size, deviceId, now);

    db.prepare(`
      INSERT INTO device_sync_state (device_id, path, last_synced_sha256)
      VALUES (?, ?, ?)
      ON CONFLICT(device_id, path) DO UPDATE SET last_synced_sha256 = excluded.last_synced_sha256
    `).run(deviceId, normalized, sha256);

    console.log(`[UPLOAD] ${deviceId} -> ${normalized} (${size} B)`);
    res.status(200).json({ ok: true, sha256, size });
  } catch (err) {
    console.error(`[UPLOAD ERROR] ${normalized}:`, err);
    res.status(500).json({ error: 'Failed to store file' });
  }
});

/**
 * GET /api/files/*
 * Streams raw file download to Vita and records the device's synced hash.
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

app.listen(PORT, '0.0.0.0', () => {
  console.log(`Vita Save Server listening on http://0.0.0:${PORT}`);
  console.log(`Saves directory: ${SAVES_DIR}`);
});
