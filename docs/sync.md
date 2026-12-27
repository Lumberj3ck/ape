# Sync between devices

Settings, Sync. It works with Cloudflare R2, Amazon S3, Backblaze B2 and other S3-compatible
buckets, and takes the place of the plugins Remotely Save and Self-hosted LiveSync. A new bucket gets
the format of Remotely Save with its encryption method "rclone crypt", so `rclone` can read it
without this app. Existing buckets of both plugins can be used, also together with Obsidian.

For a bucket of LiveSync, the password is its end-to-end encryption passphrase, and the folder is its
bucket prefix, which is mostly empty. Its settings are read from the bucket, so sync once in Obsidian
first. Not supported: LiveSync with CouchDB or directly between devices, a key of its own for names
("ID derivation"), and its sync of hidden files and settings.

For R2: create a bucket, then an API token with "Object Read & Write" for this bucket only. Enter
the S3 API address, the bucket, both keys, and a password of your own. "Set up another device" then
shows a code for the camera of the phone, with everything but the password.

- Contents and names of notes are encrypted on the device. The provider sees how many files there
  are, how large they are, when they changed, and the name of the folder in the bucket. Without the
  password nobody can get the notes back, you included.
- It syncs on start, five seconds after changes, every five minutes, and when the phone app is left
  or opened.
- If a note changed on two devices, both changes are merged. Where they touch the same lines, both
  versions are kept, the second one as "name (other version)". A change wins over a deletion.
- What was deleted elsewhere goes to `.trash` in the vault. If more than half of the files would be
  deleted, it asks first.
- Hidden files stay on the device, except the settings for daily notes, templates, bookmarks and
  property types. In a bucket of LiveSync these stay on the device too, and Remotely Save only sends
  them from Obsidian if it is set to sync the settings folder. Ape asks once where daily notes go then.
- Files over 200 MB are left out.
