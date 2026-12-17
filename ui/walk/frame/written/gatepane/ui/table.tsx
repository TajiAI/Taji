// `gatepane`'s own file: a titled table of `[name, value]` rows, each cell's `data-eid` its row's name.
export function Table(p: { title: string; rows: [string, string][] }) {
  return (
    <table>
      <caption data-eid="gatepane.title">{p.title}</caption>
      <tbody>
        {p.rows.map(([name, value]) => (
          <tr key={name}>
            <th>{name}</th>
            <td data-eid={`gatepane.${name}`}>{value}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
