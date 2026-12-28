// Plain shaders of each model, for what each feature level takes.
#define PLAIN(model) \
    float4 vertex##model(float4 at : POSITION) : SV_Position { return at; } \
    float4 pixel##model() : SV_Target { return 1; }
PLAIN(91) PLAIN(93) PLAIN(40) PLAIN(41) PLAIN(50)

struct Point {
    float4 at : SV_Position;
    float4 more : MORE;
};
RWByteAddressBuffer bytes : register(u0);
#define MORE(model) \
    [numthreads(1, 1, 1)] void compute##model() { bytes.Store(0, 1); } \
    [maxvertexcount(1)] void geometry##model(point Point from[1], inout PointStream<Point> made) { made.Append(from[0]); }
MORE(40) MORE(41) MORE(50)
