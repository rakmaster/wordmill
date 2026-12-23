# Wordmill Cloud private preview

Cloud is optional. Writing and exporting your manuscript stay free.

Open Settings → Wordmill Cloud and choose **Sign in to Wordmill Cloud**. Use the invited Google account and check that Wordmill and the browser show the same eight characters before connecting. Choose a workspace to see its plan. **Refresh subscription** checks again after a billing change. This preview shows sandbox coverage. Signing in does not enroll a book. Previously enabled services can resume when coverage is confirmed.

Use **Sign out** to disconnect this installation. If this computer is unavailable, open [your account](https://cloud.wordmill.app/account.html) and disconnect its device ID. Reconnect after 30 days. Sign-in requires an unlocked system credential store including Secret Service on Linux. No refresh credential goes in the book or settings file. The app keeps its signed status in memory for up to 15 minutes and rechecks every five minutes. Local writing, history and ordinary exports continue without Cloud.

## Choose services for a book

Subscribers can choose encrypted remote backups, provenance tracking, both or neither when creating a manuscript. Both start unchecked. **Not now** keeps the book local. To change your mind, open **Settings → Wordmill Cloud → Managed manuscripts** and choose **Add manuscript** or **Manage**. Existing books may need to be opened once on this device. The local list remembers paths on this computer. Titles and paths stay off the server.

Recording builds a history of revisions. Turn on session recording and Manuscript Witness checkpoints separately to add activity and independently dated evidence for an agent or publisher. The record begins when you enable it.

## Security & Recovery

Choose **Settings → Security & Recovery** to verify your saved recovery key. To replace it, confirm your current key and save the new one. This changes future backups for this account and workspace on this computer. Older backups, including queued copies, still need the previous key.

**File → Restore → Backup** opens a local encrypted file. **Cloud Backup** opens remote history after sign-in. Restore as a new book to recover a separate copy and any attached Cloud writing history. To replace your current revision, review the titles and word count before confirming. Wordmill first keeps a copy in local History. Replacement keeps the open book’s tracking identity and records restored changes when recording is active. Remote replacement is available only for the same backup series.

## Make an encrypted copy

1. Open a book and choose **Settings → Wordmill Cloud**. Select a workspace you own with encrypted backup coverage.
2. Choose **File → Save As Encrypted Backup**. During first use, save the generated recovery key in a password manager under the workspace and computer name. Keep it separate from your backup files. Confirm it by entering the saved key.
3. Choose **File → Save As Encrypted Backup** again and pick a new filename. Wordmill saves a local `.wmbak` snapshot. The preview supports up to 64 MiB of serialized book data. The original book, autosaves and local history remain unchanged and readable.
4. Test **Restore a copy with a recovery key** with the saved key before relying on a backup. Select a private location and a new filename. Open the resulting unencrypted `.novel` copy to verify the contents. Restore works while signed out and after a subscription ends.

The snapshot includes current manuscript content, notes and embedded assets. A local .wmbak excludes writing provenance, version history, external files and app preferences. Making this file does not enable Cloud uploads or synchronize keys between devices. Keep existing backup routines in place.

**Anyone with the key and file can read the book.** Avoid screen sharing during setup. Wordmill does not save the recovery key for later display. Each workspace uses a separate key on each installation with an independent credential store. Keep previous keys when switching computers or resetting the store. Signing out leaves the local backup key in the OS credential store. Google account recovery cannot unlock these files. Keep the source book if you lose a key.

## Developer notes

Run `cargo run --locked --example check_credential_store` from a normal desktop terminal to test an isolated synthetic credential across processes and verify its deletion.

Portable snapshot version 1 uses a WM1-prefixed base64url recovery key with 32 random bytes. The credential store holds a separate 32-byte master key and its recovery envelope. A local checksum detects damaged records. The service never participates in this flow.

The file begins with WMBK, version byte 1, a SHA-256 account/workspace scope digest, a 16-byte key epoch and the master key wrapped under the recovery key. Two fresh 16-byte identifiers and a wrapped per-snapshot project key follow. The encrypted manifest has a big-endian u32 envelope length. Each wrap uses ring AES-256-GCM with a fresh 12-byte nonce and 16-byte tag. Associated data covers the preceding header bytes up to the envelope, excluding the manifest length. The manifest contains a SHA-256 ciphertext digest, the big-endian u64 plaintext size and a fresh age PQ identity. The body is zlib-compressed book JSON encrypted with the [age Rust library](https://docs.rs/age/0.13.0/age/). Restore verifies the envelopes, body, size and book format before publishing a new file without overwriting an existing one.

File sizes and repeated scope and key epochs are observable. These are independent local snapshots without a trusted sequence. Cloud upload will require rollback protection, key lifecycle and device enrollment review, and an independent review of this format. Keep these archives separate from evidence submissions.

## Automatic recovery and author versions

Use synthetic books in this private preview. Sign in, select an owner workspace with backup coverage, set up a recovery key, and save the book locally. Choose **Managed manuscripts → Add manuscript → Turn on remote backups** in Wordmill Cloud settings. Save the book again to start. The book stores a random series ID. A separate local record binds consent to the workspace, installation and file path. A moved book or a new copy requires fresh enrollment.

| Action | Local result | Cloud result for an enabled book |
|---|---|---|
| Save or autosave | Normal book save and existing daily recovery history | Changed saves update one rolling recovery copy |
| Versions → Save version | Keeps a local version including unsaved edits | Queues an encrypted author version, up to ten per series |
| Automatic local safety copy before a restore | Local History only | No author version |
| Turn off remote backups | Keeps the book and local history, discards pending uploads | Existing copies remain subject to retention |

The five-minute check runs while Wordmill has the book open with the enrolled workspace selected. Missed saves are consolidated on reopening. The preview does not run a separate desktop daemon. Local History stays available without Cloud. Without a valid signed entitlement, **Save version** is local only. Versions already queued retry while the book is open. The author queue accepts up to ten pending copies totaling 64 MiB. Keep local files until upload succeeds. A version name stays local. Cloud identifies snapshots by opaque series ID, type, size and time.

Open **Cloud backup history** in the book settings or choose **File → Restore → Cloud Backup** to restore a version or the rolling copy to a new file with the recovery key. Restoring a copy does not enroll it. Storage limits include in-progress uploads. A replacement needs space alongside the previous copy. Only successful commits prune older snapshots. When backup coverage lapses, Cloud stops accepting writes and gives the owner 30 days to restore existing copies after loss of coverage is detected.

## Automatic writing provenance

Use a sample book only. Save it locally, select an owner workspace with recording coverage and open **Settings → Wordmill Cloud → Managed manuscripts → Manage → Provenance tracking**. Choose **Turn on provenance tracking**, then save. Look for **Recording locally** in the editor. Backups are a separate choice.

The initial body text forms a baseline. Type a sentence, paste another, then save. Check the saved additions in Cloud settings. These are Unicode character counts for edits, including text you may later remove. Titles, notes, formatting markers and generated separators are excluded. Uncertain input stays unclassified. A save or autosave with no body changes creates no new revision. Choosing **Save version** creates a separate snapshot and does not force a manuscript save.

Save before pausing. Recording resumes automatically for an enabled book at the same path on the same device when the selected workspace has valid signed coverage. A pause, detected loss of access or unobserved change can create a gap. Moving or copying the file requires separate activation and starts a separate history at the new location.

This preview saves a private encrypted journal in the local Wordmill configuration folder, limited to 16 MiB per history. A random ID goes in the book. The journal contains counts, revision relationships and a body fingerprint, without clipboard text. Preparing a publisher package adds the exact Word document to the encrypted journal. Its separate key lives in the system credential store. Without a successful Cloud backup, losing the device key can lose the history. Recording errors leave manuscript saves available.

## Optional writing sessions (OMP S1)

With provenance enabled, check **Record writing sessions for this book (OMP S1)** under **Settings → Wordmill Cloud → Managed manuscripts → Manage → Provenance tracking**. It starts off. Turn it off to keep recording revisions without adding session dates. Earlier summaries remain in the encrypted journal. This choice is local to this workspace, device, book and path. A restored copy requires fresh consent.

Type or paste into the manuscript and save. Expand **Review recorded activity**, then a month and a UTC date. The review lists sessions, session editing minutes and revisions. It also shows additions and removals by source for dated revisions. Coverage counts revisions. Earlier or undated work stays unassigned.

Each UTC minute with a recorded body edit counts once per session, even across multiple saves. Reading, focusing the editor, idle time and saving alone add no minutes. A new session starts after at least 15 minutes without edits, at UTC midnight, after a gap, after pausing or when reopening the book. A detected clock discontinuity leaves affected edits undated. Dates come from this computer. Exact edit times are discarded after aggregation.

Cloud recovery copies and saved versions include captured activity inside the encrypted history. Use an S1-capable build to restore those copies. The app does not send session data to a witness or publisher. Independent receipts and portable publisher packages are separate steps.


## Recovering writing history with a Cloud backup

Enable backups and recording separately for the same saved book in the same workspace. Cloud copies include the matching journal, including its earlier revisions when recording is paused. A rolling copy uses saved data. **Versions → Save version** also includes pending edits in that version without changing the working journal. A snapshot records a gap if changes happened during a pause. Backups never pull history from another workspace, path or installation.

Restore the selected copy to a new private location using the recovery key from the original installation. Keep the destination credential store unlocked. Wordmill verifies the revision chain and manuscript body, saves the journal encrypted with a fresh device key and writes the readable book last. The recovery message confirms whether writing history was restored. The original device key is unnecessary. Neither backups nor recording start automatically. Open the restored book under the same workspace and enable recording to continue its history after a gap. Enable backups separately and set up a recovery key on the new device.

Older book-only copies remain readable. Use a build that supports writing history for newer combined snapshots. The existing encrypted envelope covers a versioned payload (WMPH, byte 1, big-endian u32 journal byte length, journal JSON, book JSON). No separate journal object, key or history metadata goes to the service. The 64 MiB uncompressed snapshot limit covers both together. The shared sandbox storage cap and retention rules still apply. If an enrolled journal cannot be verified, resolve the error and retry before relying on a new copy.

## Automatic Manuscript Witness checkpoints

Use synthetic books only. With recording and witness coverage active, open **Settings → Wordmill Cloud → Managed manuscripts → Manage → Provenance tracking**, check **Automatically request signed checkpoints** and save the book. This is a separate choice from session capture and backups. Keep the book open while sending. The editor shows pending or verified status. Settings shows the receipt count and the latest signed UTC receipt time.

The first save requests a project and a signed draft checkpoint. Later changed saves are grouped for 15 minutes after the previous receipt. Only the latest waiting draft is retained alongside any submission already underway. A save hashes the exact pretty-printed book JSON. A new random nonce hides that digest inside the commitment. The Cloud relay forwards project, sequence, previous receipt digest and commitment to Manuscript Witness. It never forwards the book, the plaintext digest, the nonce or session records. The service retains the signed record. A receipt dates acceptance of the commitment. Publisher export binding and RFC 3161 timestamps are separate work.

Before sending, Wordmill saves the private opening in the encrypted journal. Timeouts retry the identical commitment after five minutes while the book is open and covered. Pausing stops new requests. A request already sent can still complete. Enabling again retries pending work. A conflicting head or invalid signature stops submissions and preserves the queue. Keep both copies and investigate before continuing. Never continue the same chain concurrently from two restored copies.

Cloud backups made after receipt verification include receipts and private openings. Keep the original drafts if you need to demonstrate their exact contents. An ordinary local .wmbak excludes this journal. Restored books require fresh consent before sending. The private preview has a 10,000 receipt ceiling per history and uses the approved December 2026 issuer key. Key rotation requires a desktop trust update.

## Send a manuscript to an agent or publisher

Use a sample book during the preview. A covered Cloud owner can prepare a package after the first signed checkpoint. Ordinary manuscript exports remain free.

1. Save the book. Under **Settings → Wordmill Cloud → Managed manuscripts → Manage → Provenance tracking**, open **Send a manuscript to an agent or publisher**.
2. Decide what to share. The recipient gets the Word file with the byline and all receipt dates for this project. Earlier drafts stay private. Revision history adds character counts, input sources, revision relationships and gaps. Activity adds session dates, active minutes and the revisions in each session. Both choices start off.
3. Choose **Prepare and request signatures**. Wordmill freezes the files and sends a separate commitment for each one. The receipts date those commitments. Session dates come from the device. Keep signed checkpoints enabled while waiting.
4. Choose **Verify and save ZIP**. Send the readable ZIP privately. Removing the prepared copy frees space in the current journal. Older backups and any ZIP copies you saved can still contain it.
5. The recipient extracts the ZIP and follows README.txt for offline verification. Keep the original Word file unchanged and edit a separate copy. A mismatch means the selected file differs from the signed export. Ask for the original ZIP.
6. Where hosted verification accepts the issuer, get permission to upload the readable files. Under **New submission → Received a Wordmill ZIP?**, select the extracted files together. Review the files and organization, then confirm the credit charge. Hosted review supports up to 512 receipts and less than 4 MiB including upload overhead. Reports expire after 90 days or can be deleted earlier. Billing records remain.
