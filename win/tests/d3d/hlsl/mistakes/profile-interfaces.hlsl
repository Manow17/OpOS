// profile ps_4_0
interface I { float get(); };
class C : I { float get() { return 1; } };
I i;
float4 main() : SV_Target { return i.get(); }
