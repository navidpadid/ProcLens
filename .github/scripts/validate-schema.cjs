#!/usr/bin/env node
'use strict';

const fs = require('fs');
const Ajv2020 = require('ajv/dist/2020');
const addFormats = require('ajv-formats');

if (process.argv.length < 4) {
  console.error('usage: validate-schema.cjs SCHEMA DOCUMENT [DOCUMENT ...]');
  process.exit(2);
}

const schemaPath = process.argv[2];
const documents = process.argv.slice(3);
const schema = JSON.parse(fs.readFileSync(schemaPath, 'utf8'));
const ajv = new Ajv2020({ allErrors: true, strict: true });
addFormats(ajv);
const validate = ajv.compile(schema);
let failed = false;

for (const document of documents) {
  const data = JSON.parse(fs.readFileSync(document, 'utf8'));
  if (!validate(data)) {
    failed = true;
    console.error(`${document}: schema validation failed`);
    for (const error of validate.errors || []) {
      const location = error.instancePath || '/';
      console.error(`  ${location} ${error.message}`);
    }
  } else {
    console.log(`${document}: valid`);
  }
}

process.exit(failed ? 1 : 0);