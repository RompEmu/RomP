import { z } from 'astro/zod';
import { versionPattern } from './versions.mjs';
import { defineCollection } from 'astro:content';
import { docsLoader } from '@astrojs/starlight/loaders';
import { docsSchema } from '@astrojs/starlight/schema';

const version = z.union([z.literal('unreleased'), z.string().regex(versionPattern)]).optional();

export const collections = {
  docs: defineCollection({ loader: docsLoader(), schema: docsSchema({ extend: z.object({ added: version, changed: version }) }) }),
};
