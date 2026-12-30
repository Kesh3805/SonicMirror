/** A tag value in a table cell, or a dash that says the file had no such tag. */
export function TagValue({ value }: { value: string | null }) {
  if (value) return <>{value}</>;
  return (
    <>
      <span aria-hidden="true">—</span>
      <span className="sm-visually-hidden">Not in file tags</span>
    </>
  );
}
