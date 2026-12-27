# Vita Sync
Provides the ability to sync PS Vita data across devices in place of PS+ cloud saves.

[Pending Features](https://github.com/superflyxxi/vita-sync/issues?q=is%3Aissue+state%3Aopen+label%3Aenhancement)

[Known Issues](https://github.com/superflyxxi/vita-sync/issues?q=is%3Aissue+state%3Aopen+label%3Abug)

## PS Vita App
The PS Vita App starts up and syncs, by default, several saves to the server. The PS Vita should have its time set correctly (within 10 seconds of accuracy).
Files are checked for modified times newer than the last sync attempt. The server will provide back a list of files that should be downloaded and uploaded
and the app will do so.

The config for the app is saved in `/data/vita-sync/config.json`. By default, the below is used for `roots`. However, if there's something
missing, feel free to add to the config `roots` with the above and your additional directories.

```json
[
  {
    "prefix": "vita-saves",
    "path": "ux0:/user/00/savedata",
  },
  {
    "prefix": "psp-saves",
    "path": "ux0:/pspemu/PSP/SAVEDATA",
  },
  {
    "prefix": "psp-states",
    "path": "ux0:/pspemu/PSP/SAVESTATE",
  },
  {
    "prefix": "retroarch-saves",
    "path": "ux0:/data/retroarch/savefiles",
  },
  {
    "prefix": "retroarch-states",
    "path": "ux0:/data/retroarch/savestates",
  },
  {
    "prefix": "retroflow-collections",
    "path": "ux0:/data/RetroFlow/COLLECTIONS",
  },
  {
    "prefix": "retroflow-covers",
    "path": "ux0:/data/RetroFlow/COVERS",
  },
  {
    "prefix": "retroflow-backgrounds",
    "path": "ux0:/data/RetroFlow/BACKGROUNDS",
  },
]
```

## Server
The server will take a list of files and their modified times and sha hashes. The server will compare with what's existing and provide a list of files
that should be downloaded and uploaded. The data will be saved to the `DATA_DIR` (`/data` by default) directory. The account ID must exist in the `saves`
directory for syncing to be supported. You can find the account ID by starting the app.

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
