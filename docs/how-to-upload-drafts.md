# Upload videos as drafts to YouTube and TikTok

`pnpm video:publish` sends finished videos to YouTube and TikTok as drafts. On YouTube it can also schedule a video. A **publish plan** file holds each video and its metadata. The CLI does not make a video public now.

| Platform | What the CLI does | What you do after |
|---|---|---|
| YouTube | Uploads the video as **private**. If the plan gives `publishAt`, YouTube makes the video public at that time. | Check the video in YouTube Studio. |
| TikTok | Sends the video to the creator's TikTok **inbox** as a draft. | Open TikTok, tap the inbox notification, paste the caption and post or schedule it. |

The platform facts below were checked on 2026-12-07 (sources at the end). The platforms change their rules. Check them again before you depend on a limit.

## How it works

The CLI follows the publishing contract in [09 products and publishing](09-products-publishing.md): prepare, approve, then publish once with an idempotency key.

1. **Plan.** You write a plan file (format below). It names each video and its YouTube and TikTok metadata.
2. **Check** (`check`). The CLI reads the plan and each video with no network access. It runs `ffprobe` and calculates each video's SHA-256. Then it applies each platform's rules and shows what it will send. An error stops `approve` and `upload`.
3. **Approve** (`approve`). The CLI checks again. Then it records an approval in the ledger. The approval holds the SHA-256 of the plan file, the SHA-256 of each video, the targets, your OS user name and the time.
4. **Upload** (`upload --allow-network`). The CLI refuses to start in these conditions:
   - The plan file or a video changed after the approval.
   - `--allow-network` is not given.
   - Another command uses the same ledger.

   Then it sends each target in plan order. A **target** is one item on one platform. Each target has one ledger entry.

   The CLI calculates the SHA-256 of the bytes that it sends. If the file changed after the approval, the CLI does not send the last bytes, so the platform makes no video. The target becomes `failed`.
5. **Status** (`status`). The CLI shows each target's state from the ledger. With `--allow-network`, it also asks TikTok about drafts that are still in processing.

### The ledger and idempotency

The ledger is the record of every approval and upload. There is one ledger for each user, not for each checkout, so a second worktree does not send a video again:

- macOS: `~/Library/Application Support/ContentGen/publish/ledger.json`
- Other systems: `$XDG_DATA_HOME/contentgen/publish/ledger.json` (default `~/.local/share/...`)

The CLI writes the ledger with a temporary file and a rename, with file mode `0600`. It holds upload session URLs, which let a client send bytes to an open upload. `check --json` and `status --json` do not show them. The ledger holds no OAuth token.

A command locks the ledger with the file `ledger.json.lock`, which holds its process ID. If a command stops before it removes its lock (for example, after Ctrl-C), the next command stops and names the lock file. Make sure that no publish command runs, then delete the file. The CLI does not remove the lock itself, because two commands that both remove an old lock can both run.

The idempotency key of a target is the platform and the video's SHA-256. The key does not include the plan. Thus a second plan with the same video does not upload it again. To send the same video again to the same platform, delete its entry from the ledger.

The CLI also finds a plan item that went out from another video file, for example a video that you rendered again. Then `check` gives an error, because a second upload makes a second post. To post the new file as a new post, give the item a new `id`. The CLI finds the item by its `id` and the real path of the plan file. Thus, if you use a plan file again for new videos, give each item a new `id`.

If the video of an item that went out is gone, `check` gives an error for that item. To send the other items, take that item out of the plan.

Each target moves through these states:

| State | Meaning | Next `upload` run |
|---|---|---|
| `pending`, or no entry | Nothing sent. | Sends it. |
| `starting` | The CLI asked for an upload session. No video bytes went out. | Starts again. A session with no bytes makes no video. |
| `sending` | Bytes go out on a saved session. | YouTube: asks the session if it has all bytes. If not, it sends the whole video in a new session (see below). TikTok: asks the post status. If TikTok has all bytes, it waits for the draft. If the CLI did not send the last bytes, it starts again. If not, the target becomes `uncertain`. |
| `processing` | TikTok has all bytes and processes the video. | Asks the post status. |
| `done` | YouTube gave a video ID, or TikTok put the draft in the inbox. | Skips it. |
| `failed` | The platform refused the target. The ledger holds the reason. | Sends it again. |
| `uncertain` | A video can exist, but the CLI cannot prove it. | Skips it. Check the platform, then use `--retry-uncertain`. |

A target becomes `uncertain` when the CLI cannot prove whether a video exists:

- The CLI sent the last bytes and lost the answer. Then the upload session expired, YouTube refused a second send, or TikTok does not confirm the upload.
- YouTube finished the upload but gave no video ID, or an old upload session has all bytes but did not finish.

Then the platform can have the video. The CLI does not send it again by itself, because a second upload can make a duplicate post.

A later run does not continue an unfinished YouTube session. The file can change between two runs, so the CLI cannot prove which bytes the earlier run sent. The run asks the session if it has all bytes. If not, the run leaves the session and sends the whole video in a new session with the approved metadata. A session with part of the bytes makes no video.

If the old session got all bytes, the video exists with the metadata that the session started with. Then `check` says that the metadata changed after the upload.

### Stops and retries

- The CLI tries a network error or a `5xx` answer at most three times for each request, with a longer wait each time.
- **Quota or cap.** If a platform refuses for a quota or a daily cap, the CLI stops that platform for the run. The other platform continues. The remaining targets stay unsent, so the next run continues with them.
- **Expired token.** If a token does not refresh, the CLI stops that platform and tells you to run `connect` again.

### YouTube

- The CLI uses the [resumable upload protocol](https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol). It sends 8 MiB chunks. After an interruption in a run, it asks the session for the received bytes and continues from there. If that position is not in the last chunk that the CLI sent, the CLI cannot check the bytes. Then it stops YouTube for the run. A later run does not continue the session.
- The request always sets `status.privacyStatus` to `private`. YouTube makes a video **public** when this field is not given.
- **Schedule.** `publishAt` must be an ISO 8601 time with `Z` or an offset, such as `2026-12-10T09:00:00+09:00`, and a real calendar date. YouTube publishes a video at once when `publishAt` is in the past. Thus the CLI refuses a `publishAt` less than 15 minutes after the check or the start of each upload.
- **Shorts.** YouTube has no API field for Shorts. YouTube makes a video a Short when it is 3 minutes or shorter and square or vertical. `check` says if a video will be a Short.
- **Metadata rules:**
  - The title is 1 to 100 characters.
  - The description is at most 5,000 characters.
  - The title and the description cannot contain `<` or `>`.
  - The tags are at most 500 characters in total. The count includes one character between tags and two quotation marks for each tag with a space.
  - YouTube drops a duplicate tag, a tag over 100 characters and a tag of one ASCII or Latin-1 character with no error. `check` gives a warning for each.
- **Audience and disclosure.** `madeForKids` and `containsSyntheticMedia` are required in the plan. The CLI sends them as `status.selfDeclaredMadeForKids` and `status.containsSyntheticMedia`. YouTube does not require them on upload, but a person must make these choices. A missing value must not become a default.
- **Quota.** Since December 2025, uploads use their own quota: 100 uploads each day for each Google Cloud project. The Google pages do not agree on the cost of one upload. Check the quota page of your project.
- **Tokens.** In the "Testing" publishing status, Google ends a refresh token after 7 days. Then run `connect youtube` again, or publish the OAuth app.
- **Not in this version:** custom thumbnails (`thumbnails.set` works for Shorts after processing), playlists, localizations and changes to a video after upload.

### TikTok

- The CLI uses the [Content Posting API upload flow](https://developers.tiktok.com/doc/content-posting-api-get-started-upload-content) with `FILE_UPLOAD`. The video goes to the creator's inbox as a draft.
- **Caption.** The upload flow takes no caption. The plan's `caption` stays in the ledger. `upload` and `status` show it for you to paste in the app.
- **Chunks.** A video of 64,000,000 bytes or less goes in one chunk. A larger video goes in 16 MiB chunks, and the last chunk takes the remaining bytes.
- **Limits:**
  - At most 5 pending drafts in 24 hours. The CLI stops TikTok at the cap, and the next run continues.
  - 6 upload requests each minute for each token.
  - The upload URL is valid for one hour.
- **Video rules** (`check`):
  - MP4, MOV or WebM.
  - H.264, H.265, VP8 or VP9.
  - 23 to 60 frames per second.
  - 360 to 4096 pixels on each side.
  - At most 10 minutes and 4 GB.

  Most accounts can post 3 minutes, so `check` gives a warning above 3 minutes.
- **Tokens.** An access token lasts 2 hours and a refresh token 180 days. Each refresh gives a new refresh token and ends the old one. Thus the CLI reads the refresh token only from the Keychain, which must also save the new token. It saves the new token before it uploads. If the save fails, it stops. If the answer to a refresh is lost, the new token is lost too. Then run `connect tiktok` again.
- **App review.** TikTok must approve your app for the `video.upload` scope. TikTok's [guidelines](https://developers.tiktok.com/doc/content-sharing-guidelines) list "a utility tool to help upload contents to the account(s) you or your team manages" as not acceptable. Thus TikTok can refuse the review of a private tool. It is not confirmed if a sandbox or an unaudited app can use the upload flow.
- **Not in this version:** Direct Post (publish with a caption and privacy). It needs an audited app. It also has no schedule field. Unaudited apps can post only as private.

## Set up once

### Credentials

The CLI reads secrets from the macOS Keychain (service `com.contentgen.local.credentials`). An environment variable is the fallback for each Keychain item, except the TikTok refresh token. The CLI never writes a secret to the plan, the ledger or the log.

| Keychain account | Environment variable | Holds |
|---|---|---|
| `youtube-upload-client-id` | `CONTENTGEN_YOUTUBE_OAUTH_CLIENT_ID` | Google OAuth client ID |
| `youtube-upload-client-secret` | `CONTENTGEN_YOUTUBE_OAUTH_CLIENT_SECRET` | Google OAuth client secret |
| `youtube-upload-refresh-token` | `CONTENTGEN_YOUTUBE_REFRESH_TOKEN` | Written by `connect youtube` |
| `tiktok-client-key` | `CONTENTGEN_TIKTOK_CLIENT_KEY` | TikTok client key |
| `tiktok-client-secret` | `CONTENTGEN_TIKTOK_CLIENT_SECRET` | TikTok client secret |
| `tiktok-refresh-token` | None. The CLI must save each new token in the Keychain. | Written by `connect tiktok` |

To put a client ID or a secret in the Keychain, use this command. Give no value after `-w`, so `security` asks for the value and it does not go into the shell history.

```sh
security add-generic-password -U -s com.contentgen.local.credentials -a youtube-upload-client-secret -w
```

On other systems, the CLI cannot save a refresh token. TikTok changes the refresh token at each refresh. Thus TikTok uploads work only on macOS.

### YouTube

1. In Google Cloud, make a project and enable the **YouTube Data API v3**.
2. Configure the OAuth consent screen. Add your Google account as a test user.
3. Make an OAuth client of the type **Desktop app**. Put its ID and secret in the Keychain.
4. Run `pnpm video:publish -- connect youtube --allow-network`. Sign in with the account of the channel.
   - The CLI opens Google's sign-in page and listens on `http://127.0.0.1:<port>/callback/`.
   - It asks for the scope `https://www.googleapis.com/auth/youtube.upload` with PKCE (S256).

### TikTok

1. In TikTok for Developers, make an app. Add **Login Kit** for desktop and the **Content Posting API** with the upload flow.
2. Add the redirect URI `http://127.0.0.1:*/callback/`. The `*` lets the CLI use any free port. To use a fixed port, register it and give `--port`.
3. Ask for the `video.upload` scope. Put the client key and the secret in the Keychain.
4. Run `pnpm video:publish -- connect tiktok --allow-network`.
   - The desktop Login Kit page says that the PKCE challenge is the hex SHA-256 of the verifier, and the CLI sends it in that form.
   - The same page also gives a sample that does not agree. If the sign-in fails at the challenge, record the error and tell the maintainer.

## The plan file

A plan is a JSON file. A relative path in the plan is relative to the plan file. A path can also start with `~/`. Keep plans in `data/publish/plans/` at the root of the repository, which git ignores.

```json
{
  "kind": "contentgen-publish-plan",
  "schemaVersion": 1,
  "defaults": {
    "youtube": { "categoryId": "27", "madeForKids": false, "containsSyntheticMedia": false, "defaultLanguage": "en" }
  },
  "items": [
    {
      "id": "kanji-水",
      "video": "~/Movies/ContentGen/kanji-shorts/水-kanji-short.mp4",
      "youtube": {
        "title": "Japanese Kanji 水 (Water): Stroke Order & Readings | JLPT N5",
        "description": "Learn 水, the Japanese kanji for water.",
        "tags": ["kanji", "learn japanese", "jlpt n5"],
        "publishAt": "2026-12-10T09:00:00+09:00"
      },
      "tiktok": { "caption": "Kanji 水 (water) #kanji #learnjapanese" }
    }
  ]
}
```

- `id`: unique in the plan. Letters, digits, `.`, `_` and `-`, at most 80 characters.
- `video`: the video file.
- `youtube`: makes a YouTube target. The CLI merges `defaults.youtube` under it.
  - Required: `title`, `description` (can be empty), `categoryId` (digits), `madeForKids`, `containsSyntheticMedia`.
  - Optional: `tags`, `defaultLanguage`, `defaultAudioLanguage`, `publishAt`.
  - With no `publishAt`, the video stays a private draft.
- `tiktok`: makes a TikTok target. The CLI merges `defaults.tiktok` under it.
  - Optional: `caption`, at most 2,200 UTF-16 code units.
- An item needs at least one target. The CLI refuses an unknown field, so a typing error cannot drop a setting.

## Commands

Run the commands from `apps/web`. A path on the command line is relative to `apps/web`, so the examples start with `../../`. `check`, `approve`, `upload` and `status` take `--ledger <path>` to use another ledger.

```sh
pnpm video:publish -- check ../../data/publish/plans/week-1.json          # offline: what the CLI will send
pnpm video:publish -- check ../../data/publish/plans/week-1.json --json   # the same as JSON
pnpm video:publish -- approve ../../data/publish/plans/week-1.json        # record your approval of this plan and these videos
pnpm video:publish -- upload ../../data/publish/plans/week-1.json --allow-network
pnpm video:publish -- upload ../../data/publish/plans/week-1.json --allow-network --only kanji-水 --platform youtube
pnpm video:publish -- status ../../data/publish/plans/week-1.json --allow-network
pnpm video:publish -- connect youtube --allow-network
pnpm video:publish -- connect tiktok --allow-network --port 3455
```

- `--only <id>` (repeatable) and `--platform youtube|tiktok` limit `upload` to some targets. Use them to send one video first.
- `--retry-uncertain` lets `upload` send an `uncertain` target again. First check the platform for the video.

## Known gaps

- The ledger is a local file of the CLI. The Studio and the Rust Jobs do not show uploads yet. Move the ledger into Rust Jobs and SQLite when the Studio gets a publish step.
- An approval is a ledger record with the OS user name. It does not prove that a person approved: any process that can run the CLI can approve. Do not let an agent run `approve` without your instruction.
- An approval does not name the YouTube channel or the TikTok account. If you run `connect` with another account after the approval, `upload` sends the videos to that account.
- A later run sends an unfinished YouTube video again from the first byte. For long videos, record a hash of each sent chunk in the ledger, so that a later run can continue the session.
- The CLI finds an earlier upload of a plan item by the path of the plan file. If you move or copy the plan file, `check` does not find uploads of a video that you rendered again.
- The CLI does not sync the ledger directory after the rename. A power loss just after a write can lose the last state change.
- The plan has no schedule generator. Write `publishAt` for each item, or make the plan with a script.
- If YouTube processing rejects a video after upload, the CLI does not see it. Check YouTube Studio.

## Sources (checked 2026-12-07)

- YouTube: [videos.insert](https://developers.google.com/youtube/v3/docs/videos/insert), [videos resource](https://developers.google.com/youtube/v3/docs/videos), [resumable uploads](https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol), [quota costs](https://developers.google.com/youtube/v3/determine_quota_cost), [revision history](https://developers.google.com/youtube/v3/revision_history), [OAuth for desktop apps](https://developers.google.com/identity/protocols/oauth2/native-app), [refresh token expiry](https://developers.google.com/identity/protocols/oauth2#expiration), [three-minute Shorts](https://support.google.com/youtube/answer/15424877).
- TikTok: [upload flow](https://developers.tiktok.com/doc/content-posting-api-get-started-upload-content), [upload reference](https://developers.tiktok.com/doc/content-posting-api-reference-upload-video), [media transfer](https://developers.tiktok.com/doc/content-posting-api-media-transfer-guide), [post status](https://developers.tiktok.com/doc/content-posting-api-reference-get-video-status), [Login Kit for desktop](https://developers.tiktok.com/doc/login-kit-desktop), [token management](https://developers.tiktok.com/doc/oauth-user-access-token-management), [content sharing guidelines](https://developers.tiktok.com/doc/content-sharing-guidelines).
