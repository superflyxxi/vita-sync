import express from 'express';
import { PORT, SAVES_DIR } from './config.js';
import { requireRegisteredAccount } from './middleware/accountGuard.js'
import syncRoutes from './routes/sync.js';
import fileRoutes from './routes/files.js';
import { refreshSavesCache } from './services/storage.js';
import gameRoutes from './routes/games.js';

const app = express();
app.use(express.json({ limit: '10mb' }));

app.use('/api/:account_id', requireRegisteredAccount);
app.use('/api/:account_id/sync', syncRoutes);
app.use('/api/:account_id/files', fileRoutes);
app.use('/api/:account_id/games', gameRoutes);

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
