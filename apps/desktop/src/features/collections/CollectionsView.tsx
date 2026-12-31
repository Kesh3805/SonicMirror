import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useNavigate } from "react-router";
import { EmptyState } from "../../components/EmptyState";
import { ErrorNotice } from "../../components/ErrorNotice";
import { SkeletonRows } from "../../components/Skeleton";
import { ipc } from "../../ipc/client";
import { formatCount, formatDate } from "../../lib/format";
import { DiscStrip } from "../library/DiscStrip";
import { LibraryHeader } from "../library/LibraryHeader";
import { NameDialog } from "./NameDialog";
import { useCreateCollection } from "./mutations";
import { collectionKeys } from "./names";
import "../library/library.css";
import "./collections.css";

function Members({ id }: { id: string }) {
  const tracks = useQuery({
    queryKey: collectionKeys.tracks(id),
    queryFn: () => ipc.collectionTracks(id),
  });
  return tracks.data ? <DiscStrip tracks={tracks.data} /> : null;
}

/** Named collections, each with the discs of its tracks. */
export function CollectionsView() {
  const collections = useQuery({ queryKey: collectionKeys.all, queryFn: ipc.listCollections });
  const [creating, setCreating] = useState(false);
  const create = useCreateCollection();
  const navigate = useNavigate();

  const newButton = (
    <button
      type="button"
      className="sm-button sm-button-secondary"
      onClick={() => {
        create.reset();
        setCreating(true);
      }}
    >
      New collection
    </button>
  );

  return (
    <div className="sm-page">
      <LibraryHeader title="Collections" action={newButton} />

      {collections.isError ? (
        <ErrorNotice error={collections.error} onRetry={() => void collections.refetch()} />
      ) : collections.isPending ? (
        <SkeletonRows rows={6} rowHeight={32} />
      ) : collections.data.length === 0 ? (
        <EmptyState title="No collections yet." size="section">
          Collections group tracks without moving or copying files. Start an empty one, or save
          a selection from the Atlas.
        </EmptyState>
      ) : (
        <div className="sm-table-frame">
          <table className="sm-table">
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col" className="sm-group-discs">
                  <span className="sm-visually-hidden">Its tracks as discs</span>
                </th>
                <th scope="col" className="sm-col-num">
                  Tracks
                </th>
                <th scope="col" className="sm-collection-changed">
                  Changed
                </th>
              </tr>
            </thead>
            <tbody>
              {collections.data.map((c) => (
                <tr key={c.id} className="sm-group-row">
                  <td>
                    <Link
                      to={`/library/collections/${c.id}`}
                      className="sm-track-link sm-group-link"
                      title={c.name}
                    >
                      {c.name}
                    </Link>
                  </td>
                  <td className="sm-group-discs">
                    <Members id={c.id} />
                  </td>
                  <td className="sm-col-num">{formatCount(c.trackCount)}</td>
                  <td className="sm-collection-changed">{formatDate(c.updatedAtMs)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {creating && (
        <NameDialog
          title="New collection"
          submitLabel="Create"
          pending={create.isPending}
          error={create.error}
          onClose={() => setCreating(false)}
          onSubmit={(name) =>
            create.mutate(
              { name },
              { onSuccess: (c) => void navigate(`/library/collections/${c.id}`) },
            )
          }
        />
      )}
    </div>
  );
}
