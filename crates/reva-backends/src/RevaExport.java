// Exporta el análisis de Ghidra a JSON para Reva.
// Argumentos: <salida.json> <objetivo|*|-> <max_decompilar> <max_funciones> <max_strings>
//@category Reva
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileResults;
import ghidra.program.model.address.Address;
import ghidra.program.model.listing.Data;
import ghidra.program.model.listing.DataIterator;
import ghidra.program.model.listing.Function;
import ghidra.program.model.listing.FunctionIterator;
import ghidra.program.model.listing.Program;
import ghidra.program.model.mem.MemoryBlock;
import ghidra.program.model.symbol.Reference;
import ghidra.program.model.symbol.Symbol;
import ghidra.program.model.symbol.SymbolIterator;
import ghidra.program.model.symbol.SymbolTable;
import ghidra.program.model.address.AddressIterator;
import java.io.OutputStreamWriter;
import java.io.FileOutputStream;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

public class RevaExport extends GhidraScript {

    private static String q(String s) {
        if (s == null) return "null";
        StringBuilder b = new StringBuilder("\"");
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"': b.append("\\\""); break;
                case '\\': b.append("\\\\"); break;
                case '\n': b.append("\\n"); break;
                case '\r': b.append("\\r"); break;
                case '\t': b.append("\\t"); break;
                default:
                    if (c < 0x20) b.append(String.format("\\u%04x", (int) c));
                    else b.append(c);
            }
        }
        return b.append('"').toString();
    }

    private static String trunc(String s, int n) {
        if (s == null) return null;
        return s.length() > n ? s.substring(0, n) : s;
    }

    @Override
    public void run() throws Exception {
        String[] a = getScriptArgs();
        String out = a.length > 0 ? a[0] : "reva_ghidra.json";
        String target = a.length > 1 ? a[1] : "-";
        int maxDecomp = a.length > 2 ? Integer.parseInt(a[2]) : 1;
        int maxFuncs = a.length > 3 ? Integer.parseInt(a[3]) : 20000;
        int maxStrings = a.length > 4 ? Integer.parseInt(a[4]) : 5000;
        Program p = currentProgram;
        StringBuilder sb = new StringBuilder();
        sb.append("{\"program\":{");
        sb.append("\"name\":").append(q(p.getName()));
        sb.append(",\"language\":").append(q(p.getLanguageID().getIdAsString()));
        sb.append(",\"compiler\":").append(q(p.getCompilerSpec().getCompilerSpecID().getIdAsString()));
        sb.append(",\"format\":").append(q(p.getExecutableFormat()));
        sb.append(",\"image_base\":").append(q(p.getImageBase().toString()));
        sb.append(",\"sha256\":").append(q(p.getExecutableSHA256()));
        sb.append(",\"pointer_size\":").append(p.getDefaultPointerSize());
        sb.append("}");

        sb.append(",\"memory\":[");
        boolean first = true;
        for (MemoryBlock b : p.getMemory().getBlocks()) {
            if (!first) sb.append(',');
            first = false;
            sb.append("{\"name\":").append(q(b.getName()))
              .append(",\"start\":").append(q(b.getStart().toString()))
              .append(",\"end\":").append(q(b.getEnd().toString()))
              .append(",\"size\":").append(b.getSize())
              .append(",\"perms\":").append(q((b.isRead() ? "r" : "-") + (b.isWrite() ? "w" : "-") + (b.isExecute() ? "x" : "-")))
              .append(",\"initialized\":").append(b.isInitialized()).append('}');
        }
        sb.append(']');

        sb.append(",\"functions\":[");
        int n = 0;
        int total = 0;
        FunctionIterator it = p.getFunctionManager().getFunctions(true);
        while (it.hasNext()) {
            Function f = it.next();
            total++;
            if (n >= maxFuncs) continue;
            if (n > 0) sb.append(',');
            n++;
            sb.append("{\"name\":").append(q(f.getName()))
              .append(",\"entry\":").append(q(f.getEntryPoint().toString()))
              .append(",\"size\":").append(f.getBody().getNumAddresses())
              .append(",\"signature\":").append(q(trunc(f.getPrototypeString(false, false), 400)))
              .append(",\"calling_convention\":").append(q(f.getCallingConventionName()))
              .append(",\"thunk\":").append(f.isThunk())
              .append(",\"external\":").append(f.isExternal()).append('}');
        }
        sb.append("],\"function_count\":").append(total);

        SymbolTable st = p.getSymbolTable();
        sb.append(",\"imports\":[");
        first = true;
        SymbolIterator ext = st.getExternalSymbols();
        int ni = 0;
        while (ext.hasNext() && ni < 20000) {
            Symbol s = ext.next();
            if (!first) sb.append(',');
            first = false;
            ni++;
            sb.append("{\"name\":").append(q(s.getName()))
              .append(",\"library\":").append(q(s.getParentNamespace().getName())).append('}');
        }
        sb.append(']');
        sb.append(",\"exports\":[");
        first = true;
        AddressIterator ei = st.getExternalEntryPointIterator();
        int ne = 0;
        while (ei.hasNext() && ne < 20000) {
            Address ad = ei.next();
            Symbol s = st.getPrimarySymbol(ad);
            if (!first) sb.append(',');
            first = false;
            ne++;
            sb.append("{\"address\":").append(q(ad.toString()))
              .append(",\"name\":").append(q(s == null ? null : s.getName())).append('}');
        }
        sb.append(']');

        sb.append(",\"strings\":[");
        first = true;
        int ns = 0;
        DataIterator di = p.getListing().getDefinedData(true);
        while (di.hasNext() && ns < maxStrings) {
            Data d = di.next();
            if (!d.hasStringValue()) continue;
            Object v = d.getValue();
            if (v == null) continue;
            if (!first) sb.append(',');
            first = false;
            ns++;
            sb.append("{\"address\":").append(q(d.getAddress().toString()))
              .append(",\"value\":").append(q(trunc(v.toString(), 400))).append('}');
        }
        sb.append(']');

        // funciones a descompilar
        List<Function> targets = new ArrayList<>();
        if (target.equals("*")) {
            FunctionIterator ft = p.getFunctionManager().getFunctions(true);
            while (ft.hasNext() && targets.size() < maxDecomp) {
                Function f = ft.next();
                if (!f.isThunk() && !f.isExternal()) targets.add(f);
            }
        } else if (!target.equals("-") && !target.isEmpty()) {
            Function f = null;
            if (target.startsWith("0x") || target.startsWith("0X")) {
                Address ad = toAddr(target.substring(2));
                f = p.getFunctionManager().getFunctionContaining(ad);
            }
            if (f == null) {
                List<Function> fs = getGlobalFunctions(target);
                if (!fs.isEmpty()) f = fs.get(0);
            }
            if (f == null) {
                FunctionIterator ft = p.getFunctionManager().getFunctions(true);
                while (ft.hasNext()) {
                    Function g = ft.next();
                    if (g.getName().equalsIgnoreCase(target) || g.getName().endsWith(target)) { f = g; break; }
                }
            }
            if (f != null) targets.add(f);
            else sb.append(",\"target_error\":").append(q("no existe la función " + target));
        }
        sb.append(",\"decompiled\":[");
        if (!targets.isEmpty()) {
            DecompInterface ifc = new DecompInterface();
            ifc.openProgram(p);
            first = true;
            for (Function f : targets) {
                if (monitor.isCancelled()) break;
                DecompileResults r = ifc.decompileFunction(f, 120, monitor);
                if (!first) sb.append(',');
                first = false;
                sb.append("{\"name\":").append(q(f.getName()))
                  .append(",\"entry\":").append(q(f.getEntryPoint().toString()));
                if (r != null && r.decompileCompleted() && r.getDecompiledFunction() != null) {
                    sb.append(",\"c\":").append(q(r.getDecompiledFunction().getC()));
                } else {
                    sb.append(",\"error\":").append(q(r == null ? "sin resultado" : r.getErrorMessage()));
                }
                sb.append(",\"callers\":[");
                boolean f2 = true;
                for (Reference ref : getReferencesTo(f.getEntryPoint())) {
                    Function c = getFunctionContaining(ref.getFromAddress());
                    if (!f2) sb.append(',');
                    f2 = false;
                    sb.append("{\"from\":").append(q(ref.getFromAddress().toString()))
                      .append(",\"type\":").append(q(ref.getReferenceType().getName()))
                      .append(",\"function\":").append(q(c == null ? null : c.getName())).append('}');
                }
                sb.append("],\"callees\":[");
                f2 = true;
                for (Function c : f.getCalledFunctions(monitor)) {
                    if (!f2) sb.append(',');
                    f2 = false;
                    sb.append(q(c.getName()));
                }
                sb.append("]}");
            }
            ifc.dispose();
        }
        sb.append("]}");
        try (Writer w = new OutputStreamWriter(new FileOutputStream(out), StandardCharsets.UTF_8)) {
            w.write(sb.toString());
        }
        println("REVA_EXPORT_OK " + out);
    }
}
