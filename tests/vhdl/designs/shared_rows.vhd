-- IEEE 1076-2008 14.7.3.2. An override restoring a bit of a pending word
-- is part of the same update, so it must not raise an intermediate event.
entity shared_rows is end;
architecture rtl of shared_rows is
  type field_t is record value : bit_vector(7 downto 0); load : bit; end record;
  type row_t is record f : field_t; end record;
  type rows_t is array(natural range <>) of row_t;
  type state_t is record regs : rows_t(0 to 7); end record;
  signal q : state_t;
  signal clk : bit;
begin
  clk <= '1' after 1 ns;
  g : for i in 0 to 7 generate
    process(clk) begin
      q.regs(i).f.value <= x"01";
      q.regs(i).f.value(0) <= clk;
      q.regs(i).f.load <= clk;
    end process;
  end generate;
  process begin
    wait for 0 ns;
    assert not q'event and q'active severity failure;
    wait for 1 ns;
    wait for 0 ns;
    assert q'event and q'active severity failure;
    for i in 0 to 7 loop
      assert q.regs(i).f.value = x"01" and q.regs(i).f.load = '1' severity failure;
    end loop;
    report "PASS shared rows";
    wait;
  end process;
end;
