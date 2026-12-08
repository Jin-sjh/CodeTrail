#!/usr/bin/env node
// Record and verify sha256 hashes of managed files in .viberigor/manifest.json.
// Content is normalized to LF before hashing so a CRLF checkout does not look like a user edit.
// Also compares the version of the installed skills with the version the project was last set up with.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const USAGE = `Usage (run from the project root):
  node manifest.mjs hash <key>...     print the hash of each key
  node manifest.mjs record <key>...   write the current hash of each key into the manifest
  node manifest.mjs forget <key>...   remove keys from the manifest
  node manifest.mjs verify            compare every recorded key with the file on disk
  node manifest.mjs version           compare the installed skill version with the one in the manifest
  node manifest.mjs stamp             write the installed skill version into the manifest

A key is a project-relative path. "<entry file>#viberigor" means only the managed
block of that file: the lines between the viberigor:begin and viberigor:end markers.
"version" prints three lines: installed, recorded, and step, which is one of
none, patch, minor, major (also when nothing is recorded) or downgrade.
Set VIBERIGOR_MANIFEST to use a manifest path other than .viberigor/manifest.json.`;

const manifestPath = resolve(process.env.VIBERIGOR_MANIFEST ?? '.viberigor/manifest.json');
const BLOCK = '#viberigor';
const versionFile = resolve(dirname(fileURLToPath(import.meta.url)), '..', 'VERSION');
const VERSION = /^\d+\.\d+\.\d+$/;

function installedVersion() {
  if (!existsSync(versionFile)) throw new Error(`${versionFile} not found; reinstall the skills`);
  const version = readFileSync(versionFile, 'utf8').trim();
  if (!VERSION.test(version)) throw new Error(`${versionFile}: "${version}" is not a major.minor.patch version`);
  return version;
}

// Which part of the version differs decides how much an upgrade has to do.
function step(recorded, installed) {
  if (recorded == null) return 'major';
  if (!VERSION.test(recorded)) throw new Error(`manifest version "${recorded}" is not a major.minor.patch version`);
  const from = recorded.split('.').map(Number);
  const to = installed.split('.').map(Number);
  const index = from.findIndex((part, i) => part !== to[i]);
  if (index === -1) return 'none';
  return to[index] < from[index] ? 'downgrade' : ['major', 'minor', 'patch'][index];
}

function content(key) {
  const file = key.endsWith(BLOCK) ? key.slice(0, -BLOCK.length) : key;
  if (!existsSync(file)) return null;
  const text = readFileSync(file, 'utf8').replace(/\r\n/g, '\n');
  if (!key.endsWith(BLOCK)) return text;
  const lines = text.split('\n');
  const begin = lines.findIndex(line => line.includes('viberigor:begin'));
  const end = lines.findIndex(line => line.includes('viberigor:end'));
  if (begin === -1 || end <= begin) throw new Error(`${file}: managed block markers not found or out of order`);
  return lines.slice(begin + 1, end).join('\n') + '\n';
}

const hash = key => {
  const text = content(key);
  return text === null ? null : `sha256:${createHash('sha256').update(text, 'utf8').digest('hex')}`;
};

function loadManifest() {
  if (!existsSync(manifestPath)) throw new Error(`${manifestPath} not found; create it from the manifest template first`);
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
  manifest.files ??= {};
  return manifest;
}

const saveManifest = manifest => writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + '\n');

const [command, ...keys] = process.argv.slice(2);
try {
  if (command === 'hash' && keys.length) {
    for (const key of keys) console.log(`${hash(key) ?? 'MISSING'}  ${key}`);
  } else if (command === 'record' && keys.length) {
    const manifest = loadManifest();
    for (const key of keys) {
      const value = hash(key);
      if (value === null) throw new Error(`${key}: file not found`);
      manifest.files[key] = value;
      console.log(`recorded  ${key}`);
    }
    saveManifest(manifest);
  } else if (command === 'forget' && keys.length) {
    const manifest = loadManifest();
    for (const key of keys) delete manifest.files[key];
    saveManifest(manifest);
  } else if (command === 'verify') {
    const { files } = loadManifest();
    let problems = 0;
    for (const [key, recorded] of Object.entries(files)) {
      const current = hash(key);
      const state = current === null ? 'MISSING' : current === recorded ? 'ok' : 'CHANGED';
      if (state !== 'ok') problems++;
      console.log(`${state.padEnd(8)}${key}`);
    }
    console.log(problems ? `${problems} file(s) differ from the manifest.` : 'All managed files match the manifest.');
    process.exitCode = problems ? 1 : 0;
  } else if (command === 'version' && !keys.length) {
    const installed = installedVersion();
    const recorded = loadManifest().version;
    console.log(`installed  ${installed}`);
    console.log(`recorded   ${recorded ?? 'none'}`);
    console.log(`step       ${step(recorded, installed)}`);
  } else if (command === 'stamp' && !keys.length) {
    const manifest = loadManifest();
    manifest.version = installedVersion();
    saveManifest(manifest);
    console.log(`stamped   ${manifest.version}`);
  } else {
    console.error(USAGE);
    process.exitCode = 2;
  }
} catch (error) {
  console.error(`error: ${error.message}`);
  process.exitCode = 2;
}
