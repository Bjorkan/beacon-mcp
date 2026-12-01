import { openDatabase } from './database.mts';
import { config } from './server.mts';
import { secret } from './secrets.mts';

// Offline only: the same flock rejects use while the broker is running.
const [command, confirmation] = process.argv.slice(2);
if (!['status','invalidate-authorizations'].includes(command) ||
    (command === 'invalidate-authorizations' && confirmation !== '--confirm')) {
  console.error('Usage: node admin.mts status | invalidate-authorizations --confirm');
  process.exitCode = 2;
} else {
  let db: Awaited<ReturnType<typeof openDatabase>> | undefined;
  try {
    process.umask(0o077);
    const cfg = config(process.env);
    db = await openDatabase({ directory: process.env.BROKER_DATA_DIR,
      key: secret(process.env, 'BROKER_STORAGE_KEY'), issuer: cfg.issuer, resource: cfg.resource });
    if (command === 'invalidate-authorizations') {
      await db.invalidateAuthorizations();
      console.log('OAuth authorizations invalidated; Beacon sessions queued for cleanup.');
    } else {
      console.log(JSON.stringify(await db.status(), null, 2));
    }
  } catch {
    console.error('Broker maintenance failed; verify configuration, key, storage and exclusive ownership.');
    process.exitCode = 1;
  } finally { if (db) await db.close(); }
}
