import express from 'express';
import { PORT, SAVES_DIR } from './config.js';
import { requireAuth } from './middleware/auth.js';
import syncRoutes from './routes/sync.js';
import fileRoutes from './routes/files.js';
import { refreshSavesCache } from './services/storage.js';

const app = express();
app.use(express.json({ limit: '10mb' }));

// Protect all /api routes with Bearer token auth
app.use('/api', requireAuth);

// actual routes
app.use('/api/:account_id/sync', syncRoutes);
app.use('/api/:account_id/files', fileRoutes);

const server = app.listen(PORT, '0.0.0.0', async () => {
  console.log(`Saves directory: ${SAVES_DIR}`);
  await refreshSavesCache();
  console.log(`Vita Sync Server listening on http://0.0.0:${PORT}`);
});

function shutdown(signal) {
  console.log(`\nReceived ${signal}, shutting down...`);
  server.close(() => process.exit(0));
  setTimeout(() => process.exit(0), 2000).unref();
}

process.on('SIGINT', () => shutdown('SIGINT'));
process.on('SIGTERM', () => shutdown('SIGTERM'));
