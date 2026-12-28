import fs from 'node:fs';
import path from 'node:path';

export const PORT = process.env.PORT || 3000;
export const DATA_DIR = process.env.DATA_DIR || path.resolve('./data');
export const SAVES_DIR = path.join(DATA_DIR, 'saves');
export const HISTORY_DIR = path.join(DATA_DIR, 'history');
export const MAX_HISTORY_PER_FILE = Number(process.env.MAX_HISTORY_PER_FILE || 5);

fs.mkdirSync(SAVES_DIR, { recursive: true });
fs.mkdirSync(HISTORY_DIR, { recursive: true });
