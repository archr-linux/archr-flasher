// Run with node --test tests/flash-errors.mjs. Exercise the shipped matcher.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const read = path => readFileSync(new URL('../src/' + path, import.meta.url), 'utf8');
const matcher = read('main.js').match(/function translateError\(msg\) \{[\s\S]*?\n\}/)[0];
const translate = runInNewContext('(' + matcher + ')', { t: key => key });
const cases = [
  ['err:image_no_board_config extlinux/extlinux.conf.rg43h-pro is empty', 'error_rg43h_config'],
  ['err:image_no_board_config extlinux/extlinux.conf.rg43h-pro (missing extlinux/extlinux.conf.rg43h-pro)', 'error_rg43h_config'],
  ['err:image_no_board_config extlinux/extlinux.conf.rg43h-pro (missing dtbs/rk3562-aislpc-rg43h-pro.dtb)', 'error_no_board_config'],
  ['err:media (write win 23, offset 4194304)', 'error_media'],
  ['err:media (write win 21, offset 0)', 'error_media'],
  ['err:verify_read (offset 0: Input/output error)', 'error_verify_read'],
  ['verify_failed (Verifying write failed.)', 'error_verify_failed'],
  ['err:device_busy (write win 5, offset 0)', 'error_device_busy'],
  ['err:folder_protection (write win 5, offset 0)', 'error_folder_protection'],
  ['err:write_protected (write win 19, offset 0)', 'error_write_protected'],
  ['err:image_no_board_config extlinux/extlinux.conf.g350 (missing DTB)', 'error_no_board_config'],
  ['err:card_in_use sdb1', 'error_card_in_use'],
];
for (const locale of ['en','pt-BR','es','ru','zh']) {
  test('storage errors in ' + locale, () => {
    const dict = JSON.parse(read('i18n/'+locale+'.json'));
    for (const [message, key] of cases) {
      // The log pathname is diagnostic data. It must not trigger a network error.
      assert.equal(translate(message + ' (log: /home/connect/flash.log)'), key);
      assert.ok(dict[key]?.trim(), key);
    }
    assert.notEqual(dict.error_verify_failed, dict.error_verify_read);
  });
}
