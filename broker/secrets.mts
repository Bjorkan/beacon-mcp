import { openSync, fstatSync, readSync, closeSync } from 'node:fs';

// Docker Secrets, bind-mounted credentials, or environment variables. A
// configuration error never includes a file path or a credential.
export function secret(env: NodeJS.ProcessEnv, name: string): string | undefined {
  const value = env[name], file = env[name + '_FILE'];
  if (file && value) throw new Error('Set only one source for ' + name);
  if (!file) return value;
  let fd: number | undefined;
  try {
    fd = openSync(file, 'r');
    const stat = fstatSync(fd);
    if (!stat.isFile() || stat.size > 2050) throw new Error('invalid secret file');
    const bytes = Buffer.alloc(2051);
    const n = readSync(fd, bytes, 0, bytes.length, null);
    if (n > 2050) throw new Error('secret file too large');
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(0,n)).replace(/[\r\n]+$/, '');
  } catch {
    throw new Error('Cannot read ' + name + ' file');
  } finally { if (fd !== undefined) closeSync(fd); }
}
