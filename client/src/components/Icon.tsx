export function Icon(props: {
  name: string;
  size?: number;
  sm?: boolean;
  class?: string;
  style?: Record<string, string | number>;
}) {
  return (
    <img
      class={`i ${props.sm ? "sm" : ""} ${props.class ?? ""}`}
      src={`${import.meta.env.BASE_URL}icons/${props.name}.svg`}
      alt=""
      style={props.style}
      draggable={false}
    />
  );
}
