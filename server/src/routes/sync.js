import { Router } from 'express';
import { getAccountSavesMap } from '../services/storage.js';

const router = Router({ mergeParams: true });

router.post('/diff', async (req, res) => {
  const { account_id } = req.params;
  const { device_id, last_sync_at, files } = req.body;
  if (!account_id || !device_id || !Array.isArray(files)) {
    return res.status(400).json({ error: 'Invalid payload' });
  }

  try {
    const server_time = Date.now();
    const isFullScan =
      last_sync_at === undefined || last_sync_at === null || Number(last_sync_at) <= 0;
    const sinceTimestamp = isFullScan ? 0 : Number(last_sync_at);

    const serverMap = await getAccountSavesMap(account_id);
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

      if (!serverChangedSinceScan && !clientChangedSinceScan && serverFile.size === clientFile.size) {
        continue;
      }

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

    to_download.sort((a, b) => {
      const aSys = a.includes('/sce_sys/') ? 0 : 1;
      const bSys = b.includes('/sce_sys/') ? 0 : 1;
      return aSys - bSys || a.localeCompare(b);
    });

    res.json({ server_time, to_upload, to_download });
  } catch (err) {
    console.error(`[DIFF ERROR:${account_id}]`, err);
    res.status(500).json({ error: 'Failed to diff saves' });
  }
});

export default router;
