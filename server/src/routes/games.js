import { Router } from 'express';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import { pipeline } from 'node:stream/promises';
import { DATA_DIR } from '../config.js';
import { sanitizeAccountId } from '../services/storage.js';

const GAMES_DIR = path.join(DATA_DIR, 'games');
fs.mkdirSync(GAMES_DIR, { recursive: true });

const router = Router({ mergeParams: true });

function resolveGameFile(accountId, logicalPath) {
  const safeAccount = sanitizeAccountId(accountId);
  const accountRoot = path.join(GAMES_DIR, safeAccount);
  const normalized = path.posix.normalize(logicalPath).replace(/^\/+/, '');
  if (normalized.startsWith('..') || normalized.includes('../')) return null;

  const fullPath = path.join(accountRoot, normalized);
  if (!fullPath.startsWith(accountRoot + path.sep)) return null;

  return { safeAccount, accountRoot, normalized, fullPath };
}

// List all backed-up games (deduplicated across sub_keys like app/appcont/appmeta)
router.get('/', async (req, res) => {
  const safeAccount = sanitizeAccountId(req.params.account_id);
  const accountRoot = path.join(GAMES_DIR, safeAccount);
  const seen = new Set();
  const games = [];

  if (!fs.existsSync(accountRoot)) {
    return res.json({ games });
  }

  const prefixes = await fsp.readdir(accountRoot, { withFileTypes: true });
  for (const pEnt of prefixes) {
    if (!pEnt.isDirectory()) continue;
    const prefixDir = path.join(accountRoot, pEnt.name);
    const subKeys = await fsp.readdir(prefixDir, { withFileTypes: true });

    for (const sEnt of subKeys) {
      if (!sEnt.isDirectory()) continue;
      const subDir = path.join(prefixDir, sEnt.name);

      if (pEnt.name === 'retroflow-roms' || pEnt.name === 'psp-iso') {
        async function walkFiles(dir) {
          const entries = await fsp.readdir(dir, { withFileTypes: true });
          for (const ent of entries) {
            if (ent.name.startsWith('.')) continue;
            const fp = path.join(dir, ent.name);
            if (ent.isDirectory()) await walkFiles(fp);
            else if (ent.isFile()) {
              const relName = path.relative(subDir, fp).split(path.sep).join('/');
              const key = `${pEnt.name}\0${relName}`;
              if (!seen.has(key)) {
                seen.add(key);
                games.push({ prefix: pEnt.name, name: relName });
              }
            }
          }
        }
        await walkFiles(subDir);
      } else {
        const items = await fsp.readdir(subDir, { withFileTypes: true });
        for (const item of items) {
          if (item.name.startsWith('.')) continue;
          const key = `${pEnt.name}\0${item.name}`;
          if (!seen.has(key)) {
            seen.add(key);
            games.push({ prefix: pEnt.name, name: item.name });
          }
        }
      }
    }
  }

  res.json({ games });
});

// List all individual files across all sub_keys (e.g. app + appcont + appmeta) for a game
router.get('/list/:prefix/*name', async (req, res) => {
  const { account_id, prefix } = req.params;
  const gameName = Array.isArray(req.params.name)
    ? req.params.name.join('/')
    : req.params.name;

  const prefixResolved = resolveGameFile(account_id, prefix);
  if (!prefixResolved || !fs.existsSync(prefixResolved.fullPath)) {
    return res.json({ files: [] });
  }

  const files = [];
  const subKeys = await fsp.readdir(prefixResolved.fullPath, { withFileTypes: true });

  for (const sEnt of subKeys) {
    if (!sEnt.isDirectory()) continue;
    const targetResolved = resolveGameFile(account_id, `${prefix}/${sEnt.name}/${gameName}`);
    if (!targetResolved || !fs.existsSync(targetResolved.fullPath)) continue;

    const stat = await fsp.stat(targetResolved.fullPath);
    if (stat.isFile()) {
      files.push(targetResolved.normalized);
    } else if (stat.isDirectory()) {
      async function walk(dir) {
        const entries = await fsp.readdir(dir, { withFileTypes: true });
        for (const ent of entries) {
          const fp = path.join(dir, ent.name);
          if (ent.isDirectory()) await walk(fp);
          else if (ent.isFile()) {
            files.push(
              path.relative(targetResolved.accountRoot, fp).split(path.sep).join('/')
            );
          }
        }
      }
      await walk(targetResolved.fullPath);
    }
  }

  res.json({ files });
});

// Upload a game file
router.put('/files/*path', async (req, res) => {
  const logicalPath = Array.isArray(req.params.path)
    ? req.params.path.join('/')
    : req.params.path;
  const resolved = resolveGameFile(req.params.account_id, logicalPath);

  if (!resolved) {
    return res.status(400).json({ error: 'Invalid game path' });
  }

  await fsp.mkdir(path.dirname(resolved.fullPath), { recursive: true });
  await pipeline(req, fs.createWriteStream(resolved.fullPath));
  console.log(`[GAME BAK:${resolved.safeAccount}] -> ${resolved.normalized}`);
  res.status(200).json({ ok: true });
});

// Download a game file
router.get('/files/*path', (req, res) => {
  const logicalPath = Array.isArray(req.params.path)
    ? req.params.path.join('/')
    : req.params.path;
  const resolved = resolveGameFile(req.params.account_id, logicalPath);

  if (!resolved || !fs.existsSync(resolved.fullPath)) {
    return res.status(404).json({ error: 'Game file not found' });
  }

  res.sendFile(resolved.fullPath);
});

export default router;
