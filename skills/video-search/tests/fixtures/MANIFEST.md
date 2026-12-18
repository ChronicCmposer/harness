# Fixture MANIFEST

Provenance and checksums for every file under `tests/fixtures/` (design §8.1).
`tests/check_rules.py` recomputes every sha256 and requires every file to be listed.

| path | kind | how obtained | sha256 |
|---|---|---|---|
| flat/ai-code-modernization.jsonl | real | `tests/capture_fixtures.sh`: `yt-dlp --js-runtimes node:/usr/bin/node --flat-playlist --dump-json "ytsearch40:AI code modernization"` on 2026-11-17. `ytsearchdate40` is unsupported by yt-dlp 2026.10.21 (`Unsupported url scheme`), so relevance-sorted `ytsearch` was used; flat entry shape is identical. | e97da3e367bcb2ba9517e66ba97d355efc61a1c44c5a9ec284a61eefe5bee322 |
| flat/llm-legacy-code-migration.jsonl | real | same command with query `LLM legacy code migration` (ytsearch40 fallback) on 2026-11-17. | b32f56c2d7eee4ae4a897f277db755b803dea0d42aaa641feda64e3ea37141ae |
| flat/migrating-legacy-code-with-llms.jsonl | real | same command with query `migrating legacy code with llms` (ytsearch40 fallback) on 2026-11-17. | 412ad7c98c342a9ec413c332779d4d8d2cb512434e87204f34396772452a4c8d |
| full/8JA8i0Cks6Y.json | real | `yt-dlp --js-runtimes node:/usr/bin/node -J "https://www.youtube.com/watch?v=8JA8i0Cks6Y"` on 2026-11-17; normal public video (363 s). | 42cf87287a1587828e9e4093b92e9dc65eb72826b0c84cdff084d081b2b34370 |
| full/a1Aq2vf_Ujg.json | real | `yt-dlp -J` for a 39-second Short selected from the flat captures on 2026-11-17. | 17321712c903815e3a76012c914fd8e3e2a1fd1a237633daacc8af01b6fde0ff |
| full/ku7ZkL5xqo0.json | real | `yt-dlp -J` for a `was_live: true`, `live_status: was_live` VOD selected from the flat captures on 2026-11-17; proves the VOD classification branch. | 4b5a8c66147d88167878a90045a191ca52fafbfbfd3cf22c748e9d3cab8db773 |
| full/SYNTHETIC01.json | synthetic | hand-written members-only `-J` record (`availability: subscriber_only`) for the restricted-kind branch. | 4cc43d69b54c77f625763014947f48e48c3965274c080e03388123eed2259c92 |
| initial_data/videoRenderer.json | real | `curl -fsSL -A '<browser UA>' 'https://www.youtube.com/results?search_query=migrating%20legacy%20code%20with%20llms&sp=EgIIAw%3D%3D'`, then an inline brace-balanced extraction of `ytInitialData` serialized as JSON on 2026-11-17. Contains the `videoRenderer` layout. | ad2bf7e99880d7690fef734b33c6bc6ed9203aacf3b2e55c2c2f311cfe021e06 |
| rss/UC9rJrMVgcXTfa8xuMnbhAEA.xml | real | `curl -fsSL "https://www.youtube.com/feeds/videos.xml?channel_id=UC9rJrMVgcXTfa8xuMnbhAEA"` on 2026-11-17 (channel id taken from `full/8JA8i0Cks6Y.json`). | 9adea84ece59f1ea66b388dfee706c95c35aeeccd193b7af76103a1d738ddc7b |
| synthetic_bot_check.stderr | synthetic | hand-written yt-dlp bot-check stderr containing the throttle pattern. | 000367bf6c94758a1947f5c299f6925b14b5b623d42cfcfa59a760f78422cedd |
| synthetic_browse_failed.jsonl | synthetic | hand-written `browse.mjs` output line with `ok:false` (playwright missing). | 5e658afdcc99c85995635b7964e5b0274cec33fe87090c1fb56041ceea396d70 |
| synthetic_channels.txt | synthetic | hand-written valid `channels.txt` line (zero warnings). | fbf6c55341616e49a68516f8fcfe5dc05f17398723ed48c5aae234fa9a3358ff |
| synthetic_hits_all_lines.txt | synthetic | hand-written hits file exercising every §4.1.1 line type (comment, blank, `# failed:`, JSON hit, `videoId` hit, raw browse `steps` object, URL, Short URL, unparseable URL). | b34158220f32fa7c1e894c32d99b0da630bac03f8a430d59fb2a5d0a8a1f49ce |
| synthetic_hits_page.txt | synthetic | hand-written page-hits file (JSON hit plus a raw `steps` object). | 64efc01fe752b7e7bcee5a09125ac4854fe1a8096b86978177cd60826f171203 |
| synthetic_hits_web.txt | synthetic | hand-written web-hits file (URL hit plus `# failed:` reason to force `degraded`). | edbf56ddf554d77f6cb1fe1d5327a9608c2a35fecd1801f97bd2e6dc4ecb5f0b |
| synthetic_job.json | synthetic | hand-written valid job (design §4.1 example topic/queries/window). | b291c008ef64289b23c85ff1e0500cc15bc2b96fcc37a3e2e1d4934a458d8230 |
| synthetic_js_runtime_warning.stderr | synthetic | hand-written `No supported JavaScript runtime` warning. | 035081a98ffd130e8ab8a99cd304c79ba919daa99c178c9828b17ac99a8d60b7 |
| synthetic_members_only_429.stderr | synthetic | hand-written HTTP 429 throttle stderr. | 6250a33cab844f16ec70e6b5065fd456f60dbacd7599d0f53952c9fd16e22710 |
| synthetic_verified.jsonl | synthetic | hand-written verified JSONL (two in-window `kind: video` records with relevance terms) for rank shape tests. | 4f8a4b64cf59dffec48d65c27e3352d92447ce1ae58a92ef319a1c0033c4d08b |
| dataapi/search_page.json | synthetic | synthetic `search.list` response: one `youtube#video` item plus one non-video (`youtube#channel`) item. | e4842720df250c10700f27ecbaeead3b3c14744b9b096b0b79abf98aa4648b26 |
| dataapi/search_page_token.json | synthetic | synthetic `search.list` page with fewer than 50 items and a `nextPageToken` to force continued pagination. | 8fede303eb9fc1477211f8a58a6b02d5ccb5420181003588116c5ebf4e02f138 |
| dataapi/playlist_items_page.json | synthetic | synthetic `playlistItems.list` response with `contentDetails.videoPublishedAt`/`videoId`, `Private video` and `Deleted video` placeholders, and one item missing `videoId`. | cc26e361d439e52bc6f0566d449a5239c862be45524204057dbdaa8504082444 |
| dataapi/videos_full.json | synthetic | synthetic `videos.list` full video resource (snippet/contentDetails/statistics/status/liveStreamingDetails). | 175962e2f14c00cc4001bdbaf48d12afe6e8cfaa980817cc1aba4290240b9c9a |
| dataapi/videos_variants.json | synthetic | synthetic `videos.list` items with durations `P0D`/`PT0S`/`PT1M`/`P1DT0S`, hidden (absent) vs zero vs non-numeric `viewCount`. | 97728d42aedbde668ed99048630e2462e4a4a6a2f7a2e960bc23e23f50947851 |
| dataapi/videos_restricted.json | synthetic | synthetic `videos.list` items covering `ytRating: ytAgeRestricted`, regionRestriction `blocked`/`allowed`, and `privacyStatus: private`. | fa84a5b246e8e8cb4a6cce925eaff8515be193e71f5a749e5ada3bcfe9f89ef0 |
| dataapi/videos_upload_status.json | synthetic | synthetic `videos.list` items with `uploadStatus` `failed`/`rejected`/`deleted`/`uploaded` vs `processed`. | 1082da2eeebf60cc1ae8bf7383dc4b8afd43f4a0e48ef9eedd8a28428582dd82 |
| dataapi/error_200.json | synthetic | synthetic HTTP-200 body carrying an `error` object (fail-loud case). | a1803929186a92ef7ea583d9159581dfa8308a227584e4c517db4d81a4c663b2 |
| dataapi/error_403_quota.json | synthetic | synthetic 403 error body with reason `quotaExceeded`. | 4785be359aaaddcd0c0004673e92a95c8fbf2ca6cd9d6b68dd302c09c9ced3ad |
| dataapi/error_403_keyinvalid.json | synthetic | synthetic 403 error body with reason `keyInvalid`. | e08eed09f21b30e6867ca5a3c40f4c38ff463e0b43925f85aadfffdc82ae5ecd |
| dataapi/error_403_service_disabled.json | synthetic | synthetic 403 error body with reason/status `SERVICE_DISABLED`. | 192dd388e30f4548153a00a865187a585c1d57dd180d9a6a37b7bb09c87aff5b |
| dataapi/error_403_forbidden.json | synthetic | synthetic 403 error body with reason `forbidden`. | 0910396c90bdf5d9c041cd171903f47c29cf06227bd60a8915dc6cb39144cb03 |
| dataapi/token_error_echo.json | synthetic | synthetic OAuth token-endpoint error body echoing `client_secret`/tokens for scrubber tests. | 0d69c0458820945be0510e53a9e8c514dc908d4cf0fb2d3f42c0c2264e9c133a |
| dataapi/published_private_to_public.json | synthetic | synthetic `videos.list` snippet variant: private-to-public, `publishedAt` = made-public time. | 363aee36fe4d3573bf34810c1802408698caddb481539936dc35521b737fd094 |
| dataapi/published_unlisted.json | synthetic | synthetic `videos.list` snippet variant: unlisted, `publishedAt` = upload time. | 1002769af357687d4fb5007f4324b2d589069c2b8ff4f4a1fedb84075afd35df |
| dataapi/published_premiere.json | synthetic | synthetic `videos.list` snippet variant: premiere, `publishedAt` = premiere/scheduled time. | 8c0315d721250d4bbec86e8b03a40836681df93b2ae29d538b64aa978689cdc7 |

## Notes

- An **upcoming** premiere/stream fixture was **not found** in the live capture (the flat results carried no `is_upcoming` entries and no targeted search yielded one); `full/SYNTHETIC01.json` plus `classify_kind` unit tests cover the `upcoming` branch instead. This is recorded honestly rather than fabricated.
- `page/browse_ok.jsonl` is not present: `scripts/browse.mjs` is owned by wave 2 and did not exist during the one-shot capture. The capture script captures it automatically if it is re-run after wave 2 installs `playwright`.
- `ytsearchdate` is unsupported by yt-dlp 2026.10.21; flat fixtures were captured with `ytsearch40` (relevance order) but retain the same flat-entry shape the stub and parser consume.
