// Icon markup per preset (keyed by name), drawn in a 24x24 stroked SVG, shared
// by the detail view and the folder headers of the grid.
export const presetIcons: Record<string, string> = {
  "Document (couleur)": '<path d="M12 3s6 6 6 10a6 6 0 0 1-12 0c0-4 6-10 6-10z" />',
  "Stricte":
    '<path d="M4 8V4h4" /><path d="M20 8V4h-4" /><path d="M4 16v4h4" /><path d="M20 16v4h-4" />',
  "Planche (plusieurs photos)":
    '<rect x="3" y="4" width="8" height="7" /><rect x="13" y="4" width="8" height="7" /><rect x="3" y="13" width="8" height="7" /><rect x="13" y="13" width="8" height="7" />',
  "Photo sur carton":
    '<rect x="3" y="3" width="18" height="18" rx="1" /><rect x="7" y="7" width="10" height="8" />',
  "Vues stereo / photos separees":
    '<rect x="2" y="5" width="20" height="14" rx="1" /><rect x="4" y="8" width="7" height="8" /><rect x="13" y="8" width="7" height="8" />',
};
