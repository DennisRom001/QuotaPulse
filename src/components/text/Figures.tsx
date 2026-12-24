import { Fragment } from 'react';

// `code` · figures with their unit, durations kept whole: 7%, ~40, 1.2M, 5 h, 3d 0h
const TOKENS = /`([^`]+)`|(\d+[dhm](?: \d+[hms])+(?!\p{L})|~?\d+(?:[.,]\d+)*(?:\s?(?:%|[hmdKMB])(?!\p{L}))?)/gu;
const CODE = /`([^`]+)`/g;

type Props = {
  children: string;
  /** Prose such as advisory hints: only `code` is set in mono, not every digit. */
  prose?: boolean;
};

/**
 * Sets the figures (and backticked commands) of a UI string in JetBrains Mono
 * with tabular digits, leaving the words in the interface face.
 */
const Figures = ({ children, prose = false }: Props) => {
  const parts = [];
  let last = 0;
  for (const match of children.matchAll(prose ? CODE : TOKENS)) {
    if (match.index > last) parts.push(children.slice(last, match.index));
    parts.push(
      match[1] !== undefined
        ? <code key={match.index} className="qp-code">{match[1]}</code>
        : <span key={match.index} className="qp-num">{match[0]}</span>,
    );
    last = match.index + match[0].length;
  }
  if (last < children.length) parts.push(children.slice(last));
  return <Fragment>{parts}</Fragment>;
};

export default Figures;
