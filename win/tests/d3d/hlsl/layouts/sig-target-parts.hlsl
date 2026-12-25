// profile ps_4_0 ps_5_0
void main(float4 a : A, out float4 o : SV_Target, out float d : SV_Depth) { o.xw = a.y; o.y = a.y; o.z = 0; d = a.x; }
