import fs from 'node:fs';
import path from 'node:path';
import { SAVES_DIR } from '../config.js';
import { sanitizeAccountId } from '../services/storage.js';

export function requireRegisteredAccount(req, res, next) {
  const safeAccount = sanitizeAccountId(req.params.account_id);
  const accountRoot = path.join(SAVES_DIR, safeAccount);

  try {
    if (!fs.existsSync(accountRoot) || !fs.statSync(accountRoot).isDirectory()) {
      return res.status(403).json({
        error: `Account '${safeAccount}' is not registered on server`,
      });
    }
    next();
  } catch {
    res.status(500).json({ error: 'Failed to verify account directory' });
  }
}
