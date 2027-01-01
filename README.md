# Vita Sync
Provides the ability to sync PS Vita data across devices in place of PS+ cloud saves.

[Pending Features](https://github.com/superflyxxi/vita-sync/issues?q=is%3Aissue+state%3Aopen+type%3AFeature)

[Known Issues](https://github.com/superflyxxi/vita-sync/issues?q=is%3Aissue+state%3Aopen+type%3ABug)

## PS Vita App
The PS Vita App starts up and syncs, by default, several saves to the server. The PS Vita should have its time set
correctly (within 10 seconds of accuracy). The config for the app is saved in `/data/vita-sync/config.json` and can be
modified via the UI with some exceptions.

### Save Sync
Files are checked for modified times newer than the last sync attempt. The server will provide back a list of files
that should be downloaded and uploaded and the app will do so.

By default, the below is used for `sync_dirs`. However, if there's something missing, feel free to add to the config
`sync_dirs` with the below and your additional directories.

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

### Game Backup
The app also supports backup and restoring your games. The UI will show you wether the game is found locally `L`,
remotely `R`, or both `LR`. You can choose backup all your games at once or choose one at a time. Restore is only one
game at a time.

The below configs control what directories should be scanned. Feel free to try adding more to the list if there's
something missed, but the defaults include PSP games (including PS1), PS Vita Games, and RetroFlow ROMs. The `files`
attribute determines whether only files should be included in the list. If `true`, the only the files will be
considered. If `false`, the the directory underneath the path will be considered.

```json
{
  "game_dirs": {
    "vita": {
      "paths": {
        "app": "ux0:/app",
        "appcont": "ux0:/appcont",
        "appmeta": "ux0:/appmeta"
      },
      "files": false,
      "ignore": []
    },
    "psp": {
      "paths": {"game": "ux0:/pspemu/PSP/GAME"},
      "files": false,
      "ignore": []
    },
    "psp-iso": {
      "paths": {"iso": "ux0:/pspemu/PSP/ISO"},
      "files": true,
      "ignore": []
    },
    "retroflow-roms": {
      "paths": {"roms": "ux0:/data/RetroFlow/ROMS"},
      "files": true,
      "ignore": ["*.srm"]
    }
```

## Server
The server will take a list of files and their modified times and sha hashes. The server will compare with what's
existing and provide a list of files that should be downloaded and uploaded. The data will be saved to the `DATA_DIR`
(`/data` by default) directory. The account ID must exist in the `saves` directory for syncing to be supported. You can
find the account ID by starting the app.

The server will keep track of `/games`, `/saves`, and `/history` all by account ID. History keeps track of any changes
to saves, so if you ever need to rollback, you can go back to the server.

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
