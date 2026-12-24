import { ReactNode } from 'react';
import { ProviderId } from '@/types';

/*
 * Provider logos (DESIGN.md → Iconography).
 *
 * The official logos are files in src/assets/providers (see its README.md):
 * dropping `claude.svg`, `chatgpt.png`… there is all it takes. Every logo is
 * drawn in the same square slot, centred, with `object-fit: contain`. An
 * optional `<name>-dark.*` replaces it on dark surfaces.
 *
 * Until a provider has its file, the slot keeps the previous line icon.
 */

export type MarkId = ProviderId | 'litellm';

const FILE_NAMES: Record<MarkId, string> = {
  claude: 'claude',
  codex: 'chatgpt',
  antigravity: 'gemini',
  cursor: 'cursor',
  litellm: 'litellm',
};

const logoFiles = import.meta.glob<string>('../../assets/providers/*.{svg,png,webp}', {
  eager: true,
  query: '?url',
  import: 'default',
});

const logoUrl = (name: string): string | undefined =>
  Object.entries(logoFiles).find(([path]) => path.replace(/^.*\/|\.\w+$/g, '') === name)?.[1];

const marks: Record<MarkId, ReactNode> = {
  claude: (
    <>
      <circle cx="10" cy="10" r="6.75" />
      <path d="M10 6.9v6.2M7.3 8.45l5.4 3.1M7.3 11.55l5.4-3.1" />
    </>
  ),
  codex: (
    <>
      <rect x="2.75" y="3.75" width="14.5" height="12.5" rx="3" />
      <path d="M6.5 8.25 9 10l-2.5 1.75M10.75 12.25h3" />
    </>
  ),
  antigravity: <path d="M15.4 6.6A6 6 0 1 0 16 10h-5.25" />,
  cursor: <path d="M5 3.75 15.5 9.6l-4.85 1.05-2.1 4.6z" />,
  litellm: (
    <>
      <circle cx="5" cy="10" r="1.9" />
      <circle cx="15" cy="5" r="1.9" />
      <circle cx="15" cy="15" r="1.9" />
      <path d="M6.7 9.15 13.3 5.85M6.7 10.85l6.6 3.3" />
    </>
  ),
};

type ProviderMarkProps = {
  provider: MarkId;
  size?: number;
  className?: string;
};

export const ProviderMark = ({ provider, size = 20, className }: ProviderMarkProps) => {
  const logo = logoUrl(FILE_NAMES[provider]);
  const darkLogo = logoUrl(`${FILE_NAMES[provider]}-dark`);

  return (
    <span className={['qp-mark', className].filter(Boolean).join(' ')} style={{ width: size, height: size }} aria-hidden="true">
      {logo ? (
        <>
          <img src={logo} alt="" className={darkLogo ? 'on-light' : undefined} />
          {darkLogo && <img src={darkLogo} alt="" className="on-dark" />}
        </>
      ) : (
        <svg
          viewBox="0 0 20 20"
          fill="none"
          stroke="currentColor"
          // Keep the stroke optically ~1.5 px at small sizes.
          strokeWidth={size <= 14 ? 2 : 1.6}
          strokeLinecap="round"
          strokeLinejoin="round"
          focusable="false"
        >
          {marks[provider]}
        </svg>
      )}
    </span>
  );
};

type ProviderLogoProps = {
  provider: ProviderId;
  size?: number;
  // Kept for API compatibility; every placement uses the same slot.
  variant?: 'default' | 'widget-core';
};

const ProviderLogo = ({ provider, size = 18 }: ProviderLogoProps) => (
  <ProviderMark provider={provider} size={Math.max(12, size)} />
);

export default ProviderLogo;
