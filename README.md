# Vita Sync
Provides the ability to sync PS Vita data across devices in place of PS+ cloud saves.

[Pending Features](https://github.com/superflyxxi/vita-sync/issues?q=is%3Aissue+state%3Aopen+label%3Aenhancement)

[Known Issues](https://github.com/superflyxxi/vita-sync/issues?q=is%3Aissue+state%3Aopen+label%3Abug)

## PS Vita App
The PS Vita App starts up and syncs, by default, several saves to the server. The PS Vita should have its time set
correctly (within 10 seconds of accuracy). Files are checked for modified times newer than the last sync attempt. The
server will provide back a list of files that should be downloaded and uploaded and the app will do so.

The config for the app is saved in `/data/vita-sync/config.json`. By default, the below is used for `sync_dirs`.
However, if there's something missing, feel free to add to the config `sync_dirs` with the below and your additional
directories.

```json
{
  "sync_dirs": {
    "vita-saves": "ux0:/user/00/savedata",
    "psp-saves": "ux0:/pspemu/PSP/SAVEDATA",
    "psp-states": "ux0:/pspemu/PSP/SAVESTATE",
    "retroarch-saves": "ux0:/data/retroarch/savefiles",
    "retroarch-states": "ux0:/data/retroarch/savestates",
    "retroflow-collections": "ux0:/data/RetroFlow/COLLECTIONS",
    "retroflow-covers": "ux0:/data/RetroFlow/COVERS",
    "retroflow-backgrounds": "ux0:/data/RetroFlow/BACKGROUNDS",
  }
}
```

The app supports partial sync, which will scan for changed files since that last sync, and full sync, which will
capture hashes for all files to compare with server. Full sync is slower to find all the hashes, so the app will always
start with a partial sync. You can run parital sync again with [CROSS] or you can use [TRIANGLE] to trigger a full
sync.

## Server
The server will take a list of files and their modified times and sha hashes. The server will compare with what's
existing and provide a list of files that should be downloaded and uploaded. The data will be saved to the `DATA_DIR`
(`/data` by default) directory. The account ID must exist in the `saves` directory for syncing to be supported. You can
find the account ID by starting the app.

### docker-compose
```yaml
  vita-sync-server:
    image: superflyxxi/vita-sync-server:latest
    restart: unless-stopped
    user: "1000:100"
    ports:
      - "3000:3000"
    environment:
      DATA_DIR: /data
    volumes:
      - /data:/data
```

## Special Thanks
- [Sync icons created by Iconpro86 - Flaticon](https://www.flaticon.com/free-icons/sync)
