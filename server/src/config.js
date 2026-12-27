import fs from 'node:fs';
import path from 'node:path';

export const PORT = process.env.PORT || 3000;
export const API_TOKEN = process.env.API_TOKEN || 'your-secret-token';
export const DATA_DIR = process.env.DATA_DIR || path.resolve('./data');
export const SAVES_DIR = path.join(DATA_DIR, 'saves');
export const HISTORY_DIR = path.join(DATA_DIR, 'history');

fs.mkdirSync(SAVES_DIR, { recursive: true });
fs.mkdirSync(HISTORY_DIR, { recursive: true });
