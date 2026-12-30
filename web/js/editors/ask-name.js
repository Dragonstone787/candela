// A small dialog that asks for a name (a look, a palette): resolves with the
// name typed, or null when it is closed without one.

import { promptDialog } from '../ui.js';
import { messages } from '../lib/i18n.js';

const t = messages('shell.ask-name', {
  name: 'Name',
  save: 'Save',
  enter: 'Enter a name.',
  taken: 'That name is taken: saving replaces it.',
});

/**
 * @param {{ title: string, label?: string, placeholder?: string, help?: string, confirm?: string, value?: string, taken?: string[] }} o
 *   `taken`: names already used; one of them asks to replace it.
 * @returns {Promise<string | null>}
 */
export function askName({ title, label = t('name'), placeholder = '', help = '', confirm = t('save'), value = '', taken = [] }) {
  return promptDialog({
    title, label, placeholder, help, confirm, value,
    validate: (name) => (name ? '' : t('enter')),
    hint: (name) => (taken.includes(name) ? t('taken') : ''),
  });
}
