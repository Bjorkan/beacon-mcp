import { get } from 'node:http';
try {
  const host = new URL(process.env.BROKER_BEACON_ORIGIN).host;
  const req = get({ hostname: '127.0.0.1', port: 3001,
    path: '/.well-known/oauth-authorization-server/mcp-auth', headers: { Host: host },
    timeout: 2000 }, res => {
    res.resume();
    res.on('end', () => { process.exitCode = res.statusCode === 200 ? 0 : 1; });
  });
  req.on('timeout', () => req.destroy(new Error('health timeout')));
  req.on('error', () => { process.exitCode = 1; });
} catch {
  process.exitCode = 1;
}
