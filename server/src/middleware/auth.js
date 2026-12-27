import { API_TOKEN } from '../config.js';

export function requireAuth(req, res, next) {
  const auth = req.headers.authorization || '';
  if (auth !== `Bearer ${API_TOKEN}`) {
    return res.status(401).json({ error: 'Unauthorized' });
  }
  next();
}
